use conversation_model::{
    ContentBlock, Conversation, ConversationId, MessageId, MessageRole, SyncPolicy,
};
use omarchy_owui_app_core::AppCore;
use omarchy_owui_secret_storage::CredentialId;
use omarchy_owui_storage::{
    OpenWebUiAuthMode, OpenWebUiInstance, SqliteRepository, SyncQueueState,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use uuid::Uuid;

const HISTORY_CONVERSATIONS: usize = 1_000;
const MESSAGES_PER_HISTORY: usize = 8;
const LONG_BRANCH_MESSAGES: usize = 512;
const SAMPLES: usize = 20;
const STREAM_UPDATES: usize = 100;

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
        let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
    }
}

fn chained_conversation(title: String, messages: usize, marker: &str) -> (Conversation, MessageId) {
    let mut conversation = Conversation::new(title);
    let mut parent = None;
    let mut last = None;
    for index in 0..messages {
        let role = if index % 2 == 0 {
            MessageRole::User
        } else {
            MessageRole::Assistant
        };
        let body = if index == 0 {
            format!("{marker} history benchmark message {index}")
        } else {
            format!("history benchmark message {index}")
        };
        let id = conversation
            .append_message(parent, role, vec![ContentBlock::Text(body)], None, None)
            .expect("synthetic message should append");
        parent = Some(id);
        last = Some(id);
    }
    (
        conversation,
        last.expect("benchmark branch must not be empty"),
    )
}

fn percentile(samples: &mut [Duration], percentile: usize) -> f64 {
    samples.sort_unstable();
    let index = (samples.len() * percentile).div_ceil(100).saturating_sub(1);
    samples[index].as_secs_f64() * 1_000.0
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut percentile_probe = (1..=20).map(Duration::from_millis).collect::<Vec<_>>();
    assert_eq!(percentile(&mut percentile_probe, 95), 19.0);
    let mut median_probe = (1..=20).map(Duration::from_millis).collect::<Vec<_>>();
    assert_eq!(percentile(&mut median_probe, 50), 10.0);

    let database_path =
        std::env::temp_dir().join(format!("omarchy-performance-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(database_path.clone());
    let started = Instant::now();
    let (long_branch_id, stream_target_id, synced_branch_id, synced_target_id, instance_id) = {
        let mut repository = SqliteRepository::open(&database_path)?;
        for index in 0..HISTORY_CONVERSATIONS {
            let (mut conversation, _) = chained_conversation(
                format!("Benchmark history {index}"),
                MESSAGES_PER_HISTORY,
                if index % 10 == 0 {
                    "searchbenchmarkneedle"
                } else {
                    "ordinary"
                },
            );
            conversation.updated_at_ms = index as i64 + 1;
            repository.save_conversation(&conversation)?;
        }
        let (mut long_branch, last_message_id) = chained_conversation(
            "Benchmark long active branch".into(),
            LONG_BRANCH_MESSAGES,
            "longbranchneedle",
        );
        long_branch.updated_at_ms = i64::MAX - 1;
        let long_branch_id = long_branch.id;
        repository.save_conversation(&long_branch)?;

        let instance_id = Uuid::new_v4();
        let instance_key = instance_id.to_string();
        repository.save_openwebui_instance(&OpenWebUiInstance {
            id: instance_id,
            name: "Synthetic performance target".into(),
            base_url: "http://127.0.0.1:9".into(),
            email: None,
            auth_mode: OpenWebUiAuthMode::ApiKey,
            credential_id: CredentialId::new(),
            server_version: None,
            web_search: None,
            websocket: None,
            model_ids: Vec::new(),
            created_at_ms: 1,
            updated_at_ms: 1,
        })?;
        let (mut synced_branch, synced_target_id) = chained_conversation(
            "Benchmark Synced active branch".into(),
            LONG_BRANCH_MESSAGES,
            "syncedbranchneedle",
        );
        synced_branch.sync_policy = SyncPolicy::Synced;
        synced_branch.sync_instance_id = Some(instance_key.clone());
        synced_branch.updated_at_ms = i64::MAX;
        let synced_branch_id = synced_branch.id;
        repository.save_conversation_and_enqueue_sync(&synced_branch, &instance_key, 1)?;
        (
            long_branch_id,
            last_message_id,
            synced_branch_id,
            synced_target_id,
            instance_id,
        )
    };
    let seed_time_ms = started.elapsed().as_secs_f64() * 1_000.0;

    let mut app = AppCore::open(&database_path)?;
    let mut startup_samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = Instant::now();
        let reopened = AppCore::open(&database_path)?;
        let rows = reopened.list_conversations(200)?;
        assert_eq!(rows.len(), 200);
        startup_samples.push(started.elapsed());
    }

    let first_page = app.list_conversations(200)?;
    let excluded = first_page
        .iter()
        .map(|conversation| conversation.id)
        .collect::<Vec<ConversationId>>();
    let mut browsing_samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = Instant::now();
        let next_page = app.list_conversations_excluding(200, &excluded)?;
        assert_eq!(next_page.len(), 200);
        assert!(next_page
            .iter()
            .all(|conversation| !excluded.contains(&conversation.id)));
        browsing_samples.push(started.elapsed());
    }

    let mut search_samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = Instant::now();
        let results = app.search_conversations("searchbenchmarkneedle", 50)?;
        assert_eq!(results.len(), 50);
        search_samples.push(started.elapsed());
    }

    let mut branch_samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let started = Instant::now();
        let branch = app
            .load_conversation(long_branch_id)?
            .expect("synthetic branch should be persisted");
        assert_eq!(branch.messages.len(), LONG_BRANCH_MESSAGES);
        branch_samples.push(started.elapsed());
    }

    let mut streaming_conversation = app
        .load_conversation(long_branch_id)?
        .expect("synthetic stream conversation should be persisted");
    let stream_started = Instant::now();
    let mut stream_samples = Vec::with_capacity(STREAM_UPDATES);
    for index in 0..STREAM_UPDATES {
        let update_started = Instant::now();
        app.update_message_content(
            &mut streaming_conversation,
            stream_target_id,
            vec![ContentBlock::Text(format!("synthetic delta {index:04}"))],
            i64::MAX,
        )?;
        stream_samples.push(update_started.elapsed());
    }
    let stream_elapsed = stream_started.elapsed();
    let final_conversation = app
        .load_conversation(streaming_conversation.id)?
        .expect("stream updates should persist");
    let final_streamed_message = final_conversation
        .messages
        .iter()
        .find(|message| message.id == stream_target_id)
        .expect("target assistant should remain in the long branch");
    assert_eq!(
        final_streamed_message.content_blocks,
        vec![ContentBlock::Text(format!(
            "synthetic delta {:04}",
            STREAM_UPDATES - 1
        ))]
    );

    let mut synced_streaming_conversation = app
        .load_conversation(synced_branch_id)?
        .expect("synthetic Synced branch should be persisted");
    let synced_stream_started = Instant::now();
    let mut synced_stream_samples = Vec::with_capacity(STREAM_UPDATES);
    for index in 0..STREAM_UPDATES {
        let update_started = Instant::now();
        app.update_message_content(
            &mut synced_streaming_conversation,
            synced_target_id,
            vec![ContentBlock::Text(format!(
                "synthetic synced delta {index:04}"
            ))],
            i64::MAX,
        )?;
        synced_stream_samples.push(update_started.elapsed());
    }
    let synced_stream_elapsed = synced_stream_started.elapsed();
    let synced_final_conversation = app
        .load_conversation(synced_branch_id)?
        .expect("Synced partial updates should persist");
    assert!(synced_final_conversation.messages.iter().any(|message| {
        message.id == synced_target_id
            && message.content_blocks
                == vec![ContentBlock::Text(format!(
                    "synthetic synced delta {:04}",
                    STREAM_UPDATES - 1
                ))]
    }));
    assert_eq!(
        app.openwebui_sync_status(instance_id, synced_branch_id)?
            .expect("Synced streaming must retain a queue item")
            .state,
        SyncQueueState::Pending
    );

    println!("{{");
    println!("  \"dataset\": {{");
    println!("    \"history_conversations\": {HISTORY_CONVERSATIONS},");
    println!("    \"messages_per_history\": {MESSAGES_PER_HISTORY},");
    println!("    \"long_branch_messages\": {LONG_BRANCH_MESSAGES},");
    println!("    \"sample_count\": {SAMPLES},");
    println!("    \"stream_updates_per_policy\": {STREAM_UPDATES},");
    println!("    \"synced_stream_branch_messages\": {LONG_BRANCH_MESSAGES}");
    println!("  }},");
    println!("  \"seed_time_ms\": {:.3},", seed_time_ms);
    println!(
        "  \"open_plus_recent_200_p50_ms\": {:.3},",
        percentile(&mut startup_samples, 50)
    );
    println!(
        "  \"open_plus_recent_200_p95_ms\": {:.3},",
        percentile(&mut startup_samples, 95)
    );
    println!(
        "  \"full_history_search_50_results_p50_ms\": {:.3},",
        percentile(&mut search_samples, 50)
    );
    println!(
        "  \"full_history_search_50_results_p95_ms\": {:.3},",
        percentile(&mut search_samples, 95)
    );
    println!(
        "  \"next_200_history_page_p50_ms\": {:.3},",
        percentile(&mut browsing_samples, 50)
    );
    println!(
        "  \"next_200_history_page_p95_ms\": {:.3},",
        percentile(&mut browsing_samples, 95)
    );
    println!(
        "  \"load_long_branch_p50_ms\": {:.3},",
        percentile(&mut branch_samples, 50)
    );
    println!(
        "  \"load_long_branch_p95_ms\": {:.3},",
        percentile(&mut branch_samples, 95)
    );
    println!(
        "  \"local_stream_update_512_branch_p50_ms\": {:.3},",
        percentile(&mut stream_samples, 50)
    );
    println!(
        "  \"local_stream_update_512_branch_p95_ms\": {:.3},",
        percentile(&mut stream_samples, 95)
    );
    println!(
        "  \"local_stream_updates_per_second\": {:.3},",
        STREAM_UPDATES as f64 / stream_elapsed.as_secs_f64()
    );
    println!(
        "  \"synced_stream_update_512_branch_p50_ms\": {:.3},",
        percentile(&mut synced_stream_samples, 50)
    );
    println!(
        "  \"synced_stream_update_512_branch_p95_ms\": {:.3},",
        percentile(&mut synced_stream_samples, 95)
    );
    println!(
        "  \"synced_stream_updates_per_second\": {:.3}",
        STREAM_UPDATES as f64 / synced_stream_elapsed.as_secs_f64()
    );
    println!("}}");
    Ok(())
}
