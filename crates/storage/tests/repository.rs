use conversation_model::{ContentBlock, Conversation, MessageRole, SyncPolicy};
use omarchy_owui_storage::SqliteRepository;
use std::path::PathBuf;
use uuid::Uuid;

#[test]
fn saves_and_reloads_branched_conversation_without_duplicate_rows() {
    let mut conversation = Conversation::new("Persistent branch");
    let user = conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("First answer".into())],
            Some("openai-compatible".into()),
            Some("model-a".into()),
        )
        .unwrap();
    conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Second answer".into())],
            Some("openai-compatible".into()),
            Some("model-b".into()),
        )
        .unwrap();

    conversation.remote_mappings.insert(
        "openwebui-instance-1".into(),
        "remote-conversation-1".into(),
    );
    conversation.sync_policy = SyncPolicy::Synced;
    conversation.sync_instance_id = Some("openwebui-instance-1".into());
    conversation.messages[0]
        .remote_mappings
        .insert("openwebui-instance-1".into(), "remote-user-1".into());
    conversation.messages[1]
        .remote_mappings
        .insert("openwebui-instance-1".into(), "remote-assistant-1".into());
    conversation.messages[2]
        .remote_mappings
        .insert("openwebui-instance-1".into(), "remote-assistant-2".into());

    let mut repository = SqliteRepository::open_in_memory().unwrap();
    repository.save_conversation(&conversation).unwrap();
    conversation.messages[2].content_blocks = vec![ContentBlock::Text("Updated answer".into())];
    repository.save_conversation(&conversation).unwrap();

    let loaded = repository
        .load_conversation(conversation.id)
        .unwrap()
        .unwrap();

    assert_eq!(loaded, conversation);
    assert_eq!(loaded.messages.len(), 3);
    assert_eq!(loaded.messages[1].parent_id, Some(user));
    assert_eq!(loaded.messages[2].parent_id, Some(user));
}

#[test]
fn finds_conversation_by_instance_scoped_remote_mapping() {
    let mut conversation = Conversation::new("Mapped remote chat");
    conversation
        .remote_mappings
        .insert("instance-a".into(), "remote-chat-a".into());
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    repository.save_conversation(&conversation).unwrap();

    let found = repository
        .load_conversation_by_remote_mapping("instance-a", "remote-chat-a")
        .unwrap();
    let wrong_instance = repository
        .load_conversation_by_remote_mapping("instance-b", "remote-chat-a")
        .unwrap();

    assert_eq!(found.unwrap().id, conversation.id);
    assert!(wrong_instance.is_none());
}

#[test]
fn refuses_duplicate_remote_chat_mapping_within_an_instance() {
    let mut first = Conversation::new("First");
    first
        .remote_mappings
        .insert("instance-a".into(), "remote-chat-a".into());
    let mut second = Conversation::new("Second");
    second
        .remote_mappings
        .insert("instance-a".into(), "remote-chat-a".into());
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    repository.save_conversation(&first).unwrap();

    let error = repository.save_conversation(&second).unwrap_err();

    assert!(matches!(
        error,
        omarchy_owui_storage::StorageError::DuplicateRemoteMapping { .. }
    ));
}

#[test]
fn lists_conversations_by_recent_activity() {
    let mut older = Conversation::new("Older");
    older.updated_at_ms = 100;
    let mut newer = Conversation::new("Newer");
    newer.updated_at_ms = 200;

    let mut repository = SqliteRepository::open_in_memory().unwrap();
    repository.save_conversation(&older).unwrap();
    repository.save_conversation(&newer).unwrap();

    let listed = repository.list_conversations(10).unwrap();

    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, newer.id);
    assert_eq!(listed[1].id, older.id);
    assert_eq!(listed[0].title, "Newer");
}

#[test]
fn excluding_loaded_conversations_pages_without_skips_after_activity_changes() {
    let mut first = Conversation::new("First");
    first.updated_at_ms = 400;
    let mut second = Conversation::new("Second");
    second.updated_at_ms = 300;
    let mut third = Conversation::new("Third");
    third.updated_at_ms = 200;
    let mut fourth = Conversation::new("Fourth");
    fourth.updated_at_ms = 100;
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    for conversation in [&first, &second, &third, &fourth] {
        repository.save_conversation(conversation).unwrap();
    }

    let page = repository.list_conversations(2).unwrap();
    assert_eq!(
        page.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![first.id, second.id]
    );

    third.updated_at_ms = 500;
    repository.save_conversation(&third).unwrap();
    let next_page = repository
        .list_conversations_excluding(2, &[first.id, second.id])
        .unwrap();
    assert_eq!(
        next_page.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![third.id, fourth.id]
    );
}

#[test]
fn searches_conversation_titles_and_message_text() {
    let mut matching = Conversation::new("Project notes");
    matching
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("needle in the transcript".into())],
            None,
            None,
        )
        .unwrap();
    let title_match = Conversation::new("needle in title");
    let unrelated = Conversation::new("Another chat");

    let mut repository = SqliteRepository::open_in_memory().unwrap();
    repository.save_conversation(&matching).unwrap();
    repository.save_conversation(&title_match).unwrap();
    repository.save_conversation(&unrelated).unwrap();

    let results = repository.search_conversations("needle", 10).unwrap();

    assert_eq!(results.len(), 2);
    assert!(results
        .iter()
        .any(|result| result.conversation_id == matching.id));
    assert!(results
        .iter()
        .any(|result| result.conversation_id == title_match.id));
    let message_result = results
        .iter()
        .find(|result| result.message_id.is_some())
        .unwrap();
    assert!(message_result.excerpt.contains("needle in the transcript"));
    assert!(!message_result.excerpt.contains("\"type\""));
}

#[test]
fn search_index_tracks_renames_message_edits_and_deletions() {
    let mut conversation = Conversation::new("old topic");
    conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("old body".into())],
            None,
            None,
        )
        .unwrap();
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    repository.save_conversation(&conversation).unwrap();

    conversation.title = "new topic".into();
    conversation.messages[0].content_blocks = vec![ContentBlock::Text("new body".into())];
    repository.save_conversation(&conversation).unwrap();

    assert!(repository
        .search_conversations("old", 10)
        .unwrap()
        .is_empty());
    let title_hit = repository.search_conversations("topic", 10).unwrap();
    assert_eq!(title_hit.len(), 1);
    assert!(title_hit[0].message_id.is_none());
    let message_hit = repository.search_conversations("body", 10).unwrap();
    assert_eq!(message_hit.len(), 1);
    assert!(message_hit[0].message_id.is_some());
    repository.delete_conversation(conversation.id).unwrap();
    assert!(repository
        .search_conversations("topic", 10)
        .unwrap()
        .is_empty());
}

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn legacy_database_migrates_message_remote_mappings_column() {
    let path = std::env::temp_dir().join(format!("omarchy-owui-legacy-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE conversations (
                    id TEXT PRIMARY KEY NOT NULL, title TEXT NOT NULL,
                    created_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL,
                    active_message_id TEXT, remote_mappings_json TEXT NOT NULL
                );
                CREATE TABLE messages (
                    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
                    conversation_id TEXT NOT NULL, message_id TEXT NOT NULL,
                    parent_message_id TEXT, role_json TEXT NOT NULL,
                    timestamp_ms INTEGER NOT NULL, provider TEXT, model TEXT,
                    content_blocks_json TEXT NOT NULL, metadata_json TEXT NOT NULL,
                    UNIQUE (conversation_id, message_id)
                );",
            )
            .unwrap();
    }

    let mut repository = SqliteRepository::open(&path).unwrap();
    let mut conversation = Conversation::new("Legacy database");
    let message_id = conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Mapped".into())],
            None,
            None,
        )
        .unwrap();
    conversation.messages[0]
        .remote_mappings
        .insert("instance-a".into(), "remote-message-a".into());
    repository.save_conversation(&conversation).unwrap();
    let loaded = repository
        .load_conversation(conversation.id)
        .unwrap()
        .unwrap();

    assert_eq!(loaded.messages[0].id, message_id);
    assert_eq!(
        loaded.messages[0].remote_mappings["instance-a"],
        "remote-message-a"
    );
}

#[test]
fn legacy_sync_queue_migrates_remote_create_started_marker() {
    let path = std::env::temp_dir().join(format!(
        "omarchy-owui-queue-legacy-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _cleanup = TemporaryDatabase(path.clone());
    {
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE sync_queue (
                    id TEXT PRIMARY KEY NOT NULL,
                    backend TEXT NOT NULL,
                    object_type TEXT NOT NULL,
                    object_id TEXT NOT NULL,
                    operation TEXT NOT NULL,
                    created_at_ms INTEGER NOT NULL,
                    attempt_count INTEGER NOT NULL DEFAULT 0,
                    next_attempt_at_ms INTEGER NOT NULL,
                    last_error TEXT,
                    state TEXT NOT NULL,
                    generation INTEGER NOT NULL DEFAULT 1,
                    lease_until_ms INTEGER,
                    UNIQUE (backend, object_type, object_id, operation)
                );",
            )
            .unwrap();
    }

    drop(SqliteRepository::open(&path).unwrap());
    let connection = rusqlite::Connection::open(&path).unwrap();
    let migrated = connection
        .query_row(
            "SELECT EXISTS(
                SELECT 1 FROM pragma_table_info('sync_queue')
                WHERE name = 'remote_create_started'
             )",
            [],
            |row| row.get::<_, bool>(0),
        )
        .unwrap();
    assert!(migrated);
}

#[test]
fn conversation_survives_database_reopen() {
    let path = std::env::temp_dir().join(format!("omarchy-owui-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut conversation = Conversation::new("Durable history");
    conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Persist me".into())],
            None,
            None,
        )
        .unwrap();

    {
        let mut repository = SqliteRepository::open(&path).unwrap();
        repository.save_conversation(&conversation).unwrap();
    }

    let repository = SqliteRepository::open(&path).unwrap();
    let loaded = repository
        .load_conversation(conversation.id)
        .unwrap()
        .unwrap();

    assert_eq!(loaded, conversation);
}

#[test]
fn composer_draft_is_per_conversation_survives_reopen_and_is_deleted_with_conversation() {
    let path = std::env::temp_dir().join(format!("omarchy-draft-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let first = Conversation::new("First");
    let second = Conversation::new("Second");
    {
        let mut repository = SqliteRepository::open(&path).unwrap();
        repository.save_conversation(&first).unwrap();
        repository.save_conversation(&second).unwrap();
        repository
            .save_composer_draft(first.id, "unsent first")
            .unwrap();
        repository
            .save_composer_draft(second.id, "unsent second")
            .unwrap();
    }
    let mut repository = SqliteRepository::open(&path).unwrap();
    assert_eq!(
        repository.load_composer_draft(first.id).unwrap().as_deref(),
        Some("unsent first")
    );
    assert_eq!(
        repository
            .load_composer_draft(second.id)
            .unwrap()
            .as_deref(),
        Some("unsent second")
    );
    repository.delete_conversation(first.id).unwrap();
    assert_eq!(repository.load_composer_draft(first.id).unwrap(), None);
    assert_eq!(
        repository
            .load_composer_draft(second.id)
            .unwrap()
            .as_deref(),
        Some("unsent second")
    );
}

#[test]
fn common_sync_base_survives_database_reopen_and_is_instance_scoped() {
    let path = std::env::temp_dir().join(format!("omarchy-owui-base-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let conversation_id = Conversation::new("Base").id;
    {
        let mut repository = SqliteRepository::open(&path).unwrap();
        repository
            .save_sync_base("instance-a", conversation_id, r#"{"revision":1}"#, 100)
            .unwrap();
    }
    let repository = SqliteRepository::open(&path).unwrap();

    assert_eq!(
        repository
            .load_sync_base("instance-a", conversation_id)
            .unwrap(),
        Some((r#"{"revision":1}"#.to_owned(), 100))
    );
    assert_eq!(
        repository
            .load_sync_base("instance-b", conversation_id)
            .unwrap(),
        None
    );
}

#[test]
fn generated_title_refresh_atomically_updates_conversation_and_matching_sync_base() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let conversation = Conversation::new("New conversation");
    repository.save_conversation(&conversation).unwrap();
    let old_base = r#"{"chat":{"title":"New conversation"}}"#;
    let new_base = r#"{"chat":{"title":"Generated title"}}"#;
    repository
        .save_sync_base("instance-a", conversation.id, old_base, 10)
        .unwrap();

    let updated = repository
        .update_conversation_title_and_sync_base_if_current(
            conversation.id,
            "instance-a",
            "New conversation",
            "Generated title",
            (old_base, 10),
            (new_base, 20),
        )
        .unwrap();

    assert!(updated);
    assert_eq!(
        repository
            .load_conversation(conversation.id)
            .unwrap()
            .unwrap()
            .title,
        "Generated title"
    );
    assert_eq!(
        repository
            .load_sync_base("instance-a", conversation.id)
            .unwrap(),
        Some((new_base.to_owned(), 20))
    );
}

#[test]
fn generated_title_refresh_does_not_overwrite_a_newer_sync_base() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let conversation = Conversation::new("New conversation");
    repository.save_conversation(&conversation).unwrap();
    let stale_base = r#"{"chat":{"title":"New conversation"}}"#;
    let newer_base = r#"{"chat":{"title":"A newer remote edit"}}"#;
    repository
        .save_sync_base("instance-a", conversation.id, stale_base, 10)
        .unwrap();
    repository
        .save_sync_base("instance-a", conversation.id, newer_base, 15)
        .unwrap();

    let updated = repository
        .update_conversation_title_and_sync_base_if_current(
            conversation.id,
            "instance-a",
            "New conversation",
            "Generated title",
            (stale_base, 10),
            (r#"{"chat":{"title":"Generated title"}}"#, 20),
        )
        .unwrap();

    assert!(!updated);
    assert_eq!(
        repository
            .load_conversation(conversation.id)
            .unwrap()
            .unwrap()
            .title,
        "New conversation"
    );
    assert_eq!(
        repository
            .load_sync_base("instance-a", conversation.id)
            .unwrap(),
        Some((newer_base.to_owned(), 15))
    );
}

#[test]
fn generated_title_refresh_does_not_overwrite_same_snapshot_with_newer_observation() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let conversation = Conversation::new("New conversation");
    repository.save_conversation(&conversation).unwrap();
    let current_base = r#"{"chat":{"title":"New conversation"}}"#;
    repository
        .save_sync_base("instance-a", conversation.id, current_base, 10)
        .unwrap();
    repository
        .save_sync_base("instance-a", conversation.id, current_base, 15)
        .unwrap();

    let updated = repository
        .update_conversation_title_and_sync_base_if_current(
            conversation.id,
            "instance-a",
            "New conversation",
            "Generated title",
            (current_base, 10),
            (r#"{"chat":{"title":"Generated title"}}"#, 20),
        )
        .unwrap();

    assert!(!updated);
    assert_eq!(
        repository
            .load_conversation(conversation.id)
            .unwrap()
            .unwrap()
            .title,
        "New conversation"
    );
    assert_eq!(
        repository
            .load_sync_base("instance-a", conversation.id)
            .unwrap(),
        Some((current_base.to_owned(), 15))
    );
}

#[test]
fn updates_streamed_message_content_without_duplicate_rows() {
    let mut conversation = Conversation::new("Streaming update");
    let user = conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let assistant = conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text(String::new())],
            Some("openai-compatible".into()),
            Some("model".into()),
        )
        .unwrap();
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    repository.save_conversation(&conversation).unwrap();
    let updated_at = conversation.updated_at_ms + 10;

    repository
        .update_message_content(
            conversation.id,
            assistant,
            vec![ContentBlock::Text("partial response".into())],
            updated_at,
        )
        .unwrap();
    let loaded = repository
        .load_conversation(conversation.id)
        .unwrap()
        .unwrap();

    assert_eq!(loaded.messages.len(), 2);
    assert_eq!(loaded.messages[1].id, assistant);
    assert_eq!(
        loaded.messages[1].content_blocks,
        vec![ContentBlock::Text("partial response".into())]
    );
    assert_eq!(loaded.updated_at_ms, updated_at);
}

#[test]
fn updating_remote_title_persists_and_updates_local_title_search_index() {
    let conversation = Conversation::new("New conversation");
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    repository.save_conversation(&conversation).unwrap();

    assert!(repository
        .update_conversation_title(conversation.id, "Generated remote title")
        .unwrap());

    let loaded = repository
        .load_conversation(conversation.id)
        .unwrap()
        .unwrap();
    assert_eq!(loaded.title, "Generated remote title");
    assert_eq!(
        repository.search_conversations("Generated", 10).unwrap()[0].title,
        "Generated remote title"
    );
}

#[test]
fn stale_remote_title_refresh_does_not_overwrite_a_newer_local_title() {
    let conversation = Conversation::new("New conversation");
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    repository.save_conversation(&conversation).unwrap();
    let title_seen_when_refresh_started = repository
        .load_conversation(conversation.id)
        .unwrap()
        .unwrap()
        .title;

    repository
        .update_conversation_title(conversation.id, "User-edited title")
        .unwrap();
    assert!(!repository
        .update_conversation_title_if_current(
            conversation.id,
            &title_seen_when_refresh_started,
            "Stale remote title",
        )
        .unwrap());

    assert_eq!(
        repository
            .load_conversation(conversation.id)
            .unwrap()
            .unwrap()
            .title,
        "User-edited title"
    );
}
