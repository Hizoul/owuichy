use conversation_model::{ContentBlock, GenerationRoute, GenerationState, MessageRole, SyncPolicy};
use omarchy_owui_app_core::AppCore;
use omarchy_owui_storage::{SqliteRepository, SyncQueueState};
use std::path::PathBuf;
use uuid::Uuid;

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn stale_direct_generation_is_interrupted_without_losing_partial_output() {
    let directory = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = directory.join(format!("owui-generation-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());

    let (conversation_id, assistant_id) = {
        let mut app = AppCore::open(&path).unwrap();
        let mut conversation = app.create_conversation("Interrupted Direct turn").unwrap();
        let user_id = app
            .append_message(
                &mut conversation,
                None,
                MessageRole::User,
                vec![ContentBlock::Text("Keep this prompt".into())],
                None,
                None,
            )
            .unwrap();
        let assistant_id = app
            .append_message(
                &mut conversation,
                Some(user_id),
                MessageRole::Assistant,
                vec![ContentBlock::Text("partial answer".into())],
                Some("openai-compatible".into()),
                Some("test-model".into()),
            )
            .unwrap();
        app.start_generation(
            &mut conversation,
            assistant_id,
            GenerationRoute::Direct,
            "dead-owner",
        )
        .unwrap();
        (conversation.id, assistant_id)
    };

    let mut restarted = AppCore::open(&path).unwrap();
    assert_eq!(restarted.recover_stale_generations(|_| false).unwrap(), 1);
    let recovered = restarted
        .load_conversation(conversation_id)
        .unwrap()
        .unwrap();
    let assistant = recovered
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();

    assert_eq!(
        assistant.generation_state(),
        Some(GenerationState::Interrupted)
    );
    assert_eq!(assistant.generation_route(), Some(GenerationRoute::Direct));
    assert_eq!(
        assistant.content_blocks,
        vec![ContentBlock::Text("partial answer".into())]
    );
    assert_eq!(recovered.active_message_id, Some(assistant_id));
    assert_eq!(recovered.messages.len(), 2);
}

#[test]
fn completed_generation_persists_its_terminal_state_and_releases_its_owner() {
    let directory = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = directory.join(format!("owui-generation-done-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());

    let (conversation_id, assistant_id) = {
        let mut app = AppCore::open(&path).unwrap();
        let mut conversation = app.create_conversation("Completed Direct turn").unwrap();
        let user_id = app
            .append_message(
                &mut conversation,
                None,
                MessageRole::User,
                vec![ContentBlock::Text("Question".into())],
                None,
                None,
            )
            .unwrap();
        let assistant_id = app
            .append_message(
                &mut conversation,
                Some(user_id),
                MessageRole::Assistant,
                vec![ContentBlock::Text("Answer".into())],
                Some("openai-compatible".into()),
                Some("test-model".into()),
            )
            .unwrap();
        app.start_generation(
            &mut conversation,
            assistant_id,
            GenerationRoute::Direct,
            "live-owner",
        )
        .unwrap();
        app.finish_generation(&mut conversation, assistant_id, GenerationState::Completed)
            .unwrap();
        (conversation.id, assistant_id)
    };

    let app = AppCore::open(&path).unwrap();
    let completed = app.load_conversation(conversation_id).unwrap().unwrap();
    let assistant = completed
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();

    assert_eq!(
        assistant.generation_state(),
        Some(GenerationState::Completed)
    );
    assert_eq!(assistant.generation_owner(), None);
}

#[test]
fn stale_openwebui_generation_is_interrupted_without_losing_partial_output() {
    let directory = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = directory.join(format!(
        "owui-openwebui-generation-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _cleanup = TemporaryDatabase(path.clone());

    let (conversation_id, assistant_id) = {
        let mut app = AppCore::open(&path).unwrap();
        let mut conversation = app
            .create_conversation("Interrupted Open WebUI turn")
            .unwrap();
        let user_id = app
            .append_message(
                &mut conversation,
                None,
                MessageRole::User,
                vec![ContentBlock::Text("Do not replay this".into())],
                None,
                None,
            )
            .unwrap();
        let assistant_id = app
            .append_message(
                &mut conversation,
                Some(user_id),
                MessageRole::Assistant,
                vec![ContentBlock::Text("partial remote answer".into())],
                None,
                None,
            )
            .unwrap();
        app.start_generation(
            &mut conversation,
            assistant_id,
            GenerationRoute::OpenWebUi,
            "dead-owner",
        )
        .unwrap();
        (conversation.id, assistant_id)
    };

    let mut restarted = AppCore::open(&path).unwrap();
    assert_eq!(restarted.recover_stale_generations(|_| false).unwrap(), 1);
    let recovered = restarted
        .load_conversation(conversation_id)
        .unwrap()
        .unwrap();
    let assistant = recovered
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();

    assert_eq!(
        assistant.generation_state(),
        Some(GenerationState::Interrupted)
    );
    assert_eq!(
        assistant.generation_route(),
        Some(GenerationRoute::OpenWebUi)
    );
    assert_eq!(assistant.generation_owner(), None);
    assert_eq!(
        assistant.content_blocks,
        vec![ContentBlock::Text("partial remote answer".into())]
    );
    assert_eq!(recovered.messages.len(), 2);
}

#[test]
fn recovering_interrupted_openwebui_generation_does_not_enqueue_a_chat_upload() {
    let directory = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = directory.join(format!("owui-generation-queue-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());

    let (conversation_id, assistant_id, queue_id) = {
        let mut app = AppCore::open(&path).unwrap();
        let mut conversation = app.create_conversation("Interrupted synced turn").unwrap();
        conversation.sync_policy = SyncPolicy::Synced;
        conversation.sync_instance_id = Some("test-instance".into());
        let user_id = app
            .append_message(
                &mut conversation,
                None,
                MessageRole::User,
                vec![ContentBlock::Text("Do not replay".into())],
                None,
                None,
            )
            .unwrap();
        let assistant_id = app
            .append_message(
                &mut conversation,
                Some(user_id),
                MessageRole::Assistant,
                vec![ContentBlock::Text("partial remote answer".into())],
                None,
                None,
            )
            .unwrap();
        app.start_generation(
            &mut conversation,
            assistant_id,
            GenerationRoute::OpenWebUi,
            "dead-owner",
        )
        .unwrap();
        let mut repository = SqliteRepository::open(&path).unwrap();
        let item = repository
            .claim_next_sync("test-instance", i64::MAX - 10_000, 1_000)
            .unwrap()
            .unwrap();
        repository.mark_sync_completed(&item).unwrap();
        (conversation.id, assistant_id, item.id)
    };

    let mut restarted = AppCore::open(&path).unwrap();
    assert_eq!(restarted.recover_stale_generations(|_| false).unwrap(), 1);
    let repository = SqliteRepository::open(&path).unwrap();
    let queue_item = repository.load_sync_item(queue_id).unwrap().unwrap();
    let recovered = restarted
        .load_conversation(conversation_id)
        .unwrap()
        .unwrap();

    assert_eq!(queue_item.state, SyncQueueState::Completed);
    assert_eq!(
        recovered
            .messages
            .iter()
            .find(|message| message.id == assistant_id)
            .unwrap()
            .generation_state(),
        Some(GenerationState::Interrupted)
    );
}

#[test]
fn failed_generation_persistence_keeps_a_failed_in_memory_state() {
    let directory = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = directory.join(format!(
        "owui-generation-save-failure-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _cleanup = TemporaryDatabase(path.clone());

    let (conversation_id, assistant_id) = {
        let mut app = AppCore::open(&path).unwrap();
        let mut conversation = app.create_conversation("Failed state persistence").unwrap();
        let user_id = app
            .append_message(
                &mut conversation,
                None,
                MessageRole::User,
                vec![ContentBlock::Text("Do not replay".into())],
                None,
                None,
            )
            .unwrap();
        let assistant_id = app
            .append_message(
                &mut conversation,
                Some(user_id),
                MessageRole::Assistant,
                vec![ContentBlock::Text("partial answer".into())],
                None,
                None,
            )
            .unwrap();
        app.start_generation(
            &mut conversation,
            assistant_id,
            GenerationRoute::Direct,
            "still-live-owner",
        )
        .unwrap();
        (conversation.id, assistant_id)
    };

    let mut app = AppCore::open(&path).unwrap();
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER fail_generation_persistence BEFORE INSERT ON conversations
             BEGIN SELECT RAISE(ABORT, 'injected generation persistence failure'); END;",
        )
        .unwrap();
    drop(connection);

    let mut conversation = app.load_conversation(conversation_id).unwrap().unwrap();
    assert!(app
        .finish_generation(&mut conversation, assistant_id, GenerationState::Failed)
        .is_err());

    let assistant = conversation
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();
    assert_eq!(assistant.generation_state(), Some(GenerationState::Failed));
    assert_eq!(assistant.generation_owner(), None);

    let persisted = app.load_conversation(conversation_id).unwrap().unwrap();
    let assistant = persisted
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();
    assert_eq!(assistant.generation_state(), Some(GenerationState::Running));
    assert_eq!(assistant.generation_owner(), Some("still-live-owner"));
    assert_eq!(persisted.messages.len(), 2);
}

#[test]
fn running_generation_without_an_owner_is_recovered_as_interrupted() {
    let directory = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = directory.join(format!(
        "owui-generation-ownerless-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _cleanup = TemporaryDatabase(path.clone());

    let (conversation_id, assistant_id) = {
        let mut app = AppCore::open(&path).unwrap();
        let mut conversation = app.create_conversation("Ownerless generation").unwrap();
        let user_id = app
            .append_message(
                &mut conversation,
                None,
                MessageRole::User,
                vec![ContentBlock::Text("Do not replay".into())],
                None,
                None,
            )
            .unwrap();
        let assistant_id = app
            .append_message(
                &mut conversation,
                Some(user_id),
                MessageRole::Assistant,
                vec![ContentBlock::Text("partial answer".into())],
                None,
                None,
            )
            .unwrap();
        app.start_generation(
            &mut conversation,
            assistant_id,
            GenerationRoute::Direct,
            "owner-to-remove",
        )
        .unwrap();
        (conversation.id, assistant_id)
    };

    let mut repository = SqliteRepository::open(&path).unwrap();
    let mut stored = repository
        .load_conversation(conversation_id)
        .unwrap()
        .unwrap();
    stored
        .messages
        .iter_mut()
        .find(|message| message.id == assistant_id)
        .unwrap()
        .set_generation_operation(GenerationRoute::Direct, GenerationState::Running, None);
    repository.save_conversation(&stored).unwrap();
    drop(repository);

    let mut restarted = AppCore::open(&path).unwrap();
    assert_eq!(
        restarted
            .recover_stale_generations(|_| panic!("ownerless generation has no live owner"))
            .unwrap(),
        1
    );
    let recovered = restarted
        .load_conversation(conversation_id)
        .unwrap()
        .unwrap();
    let assistant = recovered
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();
    assert_eq!(
        assistant.generation_state(),
        Some(GenerationState::Interrupted)
    );
    assert_eq!(assistant.generation_owner(), None);
    assert_eq!(
        assistant.content_blocks,
        vec![ContentBlock::Text("partial answer".into())]
    );
    assert_eq!(recovered.messages.len(), 2);
}

#[test]
fn ownerless_running_generation_without_a_route_is_recovered() {
    let directory = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = directory.join(format!(
        "owui-generation-route-less-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _cleanup = TemporaryDatabase(path.clone());

    let (conversation_id, assistant_id) = {
        let mut app = AppCore::open(&path).unwrap();
        let mut conversation = app.create_conversation("Route-less generation").unwrap();
        let user_id = app
            .append_message(
                &mut conversation,
                None,
                MessageRole::User,
                vec![ContentBlock::Text("Do not replay".into())],
                None,
                None,
            )
            .unwrap();
        let assistant_id = app
            .append_message(
                &mut conversation,
                Some(user_id),
                MessageRole::Assistant,
                vec![ContentBlock::Text("partial answer".into())],
                None,
                None,
            )
            .unwrap();
        app.start_generation(
            &mut conversation,
            assistant_id,
            GenerationRoute::Direct,
            "owner-to-remove",
        )
        .unwrap();
        (conversation.id, assistant_id)
    };

    let mut repository = SqliteRepository::open(&path).unwrap();
    let mut stored = repository
        .load_conversation(conversation_id)
        .unwrap()
        .unwrap();
    let assistant = stored
        .messages
        .iter_mut()
        .find(|message| message.id == assistant_id)
        .unwrap();
    assistant.metadata.remove("generation.route");
    assistant.metadata.remove("generation.owner");
    repository.save_conversation(&stored).unwrap();
    drop(repository);

    let mut restarted = AppCore::open(&path).unwrap();
    assert_eq!(
        restarted
            .recover_stale_generations(|_| panic!("ownerless generation has no live owner"))
            .unwrap(),
        1
    );
    let recovered = restarted
        .load_conversation(conversation_id)
        .unwrap()
        .unwrap();
    let assistant = recovered
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();
    assert_eq!(
        assistant.generation_state(),
        Some(GenerationState::Interrupted)
    );
    assert_eq!(assistant.generation_route(), None);
    assert_eq!(assistant.generation_owner(), None);
    assert_eq!(
        assistant.content_blocks,
        vec![ContentBlock::Text("partial answer".into())]
    );
}
