use conversation_model::{ContentBlock, Conversation, MessageRole, SyncPolicy};
use omarchy_owui_app_core::AppCore;
use omarchy_owui_storage::SqliteRepository;
use std::path::PathBuf;
use uuid::Uuid;

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn local_search_includes_temporary_session_messages_without_persisting_them() {
    let path = std::env::temp_dir().join(format!("omarchy-search-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.create_conversation("Ephemeral title").unwrap();
    let message_id = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![ContentBlock::Text("ephemeralneedle result".into())],
            None,
            None,
        )
        .unwrap();
    let second_message_id = app
        .append_message(
            &mut conversation,
            Some(message_id),
            MessageRole::Assistant,
            vec![ContentBlock::Text("ephemeralneedle second result".into())],
            None,
            None,
        )
        .unwrap();
    app.set_conversation_sync_policy(conversation.id, SyncPolicy::Temporary, None)
        .unwrap();

    let results = app.search_conversations("ephemeralneedle", 10).unwrap();

    assert_eq!(results.len(), 2);
    assert!(results
        .iter()
        .all(|result| result.conversation_id == conversation.id));
    assert!(results
        .iter()
        .any(|result| result.message_id == Some(message_id)));
    assert!(results
        .iter()
        .any(|result| result.message_id == Some(second_message_id)));
    assert!(app.load_conversation(conversation.id).unwrap().is_some());
    let persisted = SqliteRepository::open(&path).unwrap();
    assert!(persisted
        .load_conversation(conversation.id)
        .unwrap()
        .is_none());
    drop(persisted);
    app.set_conversation_sync_policy(conversation.id, SyncPolicy::LocalOnly, None)
        .unwrap();
    let mut persisted = SqliteRepository::open(&path).unwrap();
    persisted.delete_conversation(conversation.id).unwrap();
}

#[test]
fn local_search_finds_persisted_message_and_returns_readable_excerpt() {
    let path =
        std::env::temp_dir().join(format!("omarchy-search-local-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.create_conversation("Searchable local chat").unwrap();
    let message_id = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![ContentBlock::Text("indexable comet result".into())],
            None,
            None,
        )
        .unwrap();

    let results = app.search_conversations("comet", 10).unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].conversation_id, conversation.id);
    assert_eq!(results[0].message_id, Some(message_id));
    assert!(results[0].excerpt.contains("indexable comet result"));
}

#[test]
fn local_search_finds_archived_chat_beyond_recent_sidebar_limit() {
    let path =
        std::env::temp_dir().join(format!("omarchy-search-large-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let (archived_id, archived_message_id) = {
        let mut repository = SqliteRepository::open(&path).unwrap();
        let mut archived = Conversation::new("Archived conversation");
        let archived_message_id = archived
            .append_message(
                None,
                MessageRole::User,
                vec![ContentBlock::Text("uniquearchiveprobe".into())],
                None,
                None,
            )
            .unwrap();
        archived.updated_at_ms = 1;
        let archived_id = archived.id;
        repository.save_conversation(&archived).unwrap();

        for index in 0..205 {
            let mut recent = Conversation::new(format!("Recent conversation {index}"));
            recent
                .append_message(
                    None,
                    MessageRole::User,
                    vec![ContentBlock::Text(format!("ordinary message {index}"))],
                    None,
                    None,
                )
                .unwrap();
            recent.updated_at_ms = index + 2;
            repository.save_conversation(&recent).unwrap();
        }
        (archived_id, archived_message_id)
    };

    let app = AppCore::open(&path).unwrap();
    let recent = app.list_conversations(200).unwrap();
    assert_eq!(recent.len(), 200);
    assert!(!recent
        .iter()
        .any(|conversation| conversation.id == archived_id));

    let results = app.search_conversations("uniquearchiveprobe", 10).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].conversation_id, archived_id);
    assert_eq!(results[0].message_id, Some(archived_message_id));
}
