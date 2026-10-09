use conversation_model::{ContentBlock, ConversationId, MessageRole, SyncPolicy};
use omarchy_owui_app_core::AppCore;
use omarchy_owui_openwebui_protocol::to_openwebui_chat;
use omarchy_owui_storage::SqliteRepository;
use uuid::Uuid;

struct TemporaryDatabase(std::path::PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn temporary_database() -> (std::path::PathBuf, TemporaryDatabase) {
    let path = std::env::temp_dir().join(format!("omarchy-draft-{}.sqlite3", Uuid::new_v4()));
    (path.clone(), TemporaryDatabase(path))
}

#[test]
fn persistent_drafts_are_isolated_and_survive_reopen_until_cleared() {
    let (path, _cleanup) = temporary_database();
    let (first, second) = {
        let mut app = AppCore::open(&path).unwrap();
        let first = app.create_conversation("first").unwrap();
        let second = app.create_conversation("second").unwrap();
        app.save_composer_draft(first.id, "first unsent text")
            .unwrap();
        app.save_composer_draft(second.id, "second unsent text")
            .unwrap();
        (first.id, second.id)
    };

    let mut app = AppCore::open(&path).unwrap();
    assert_eq!(
        app.composer_draft(first).unwrap().as_deref(),
        Some("first unsent text")
    );
    assert_eq!(
        app.composer_draft(second).unwrap().as_deref(),
        Some("second unsent text")
    );
    app.clear_composer_draft(first).unwrap();
    assert_eq!(app.composer_draft(first).unwrap(), None);
    assert_eq!(
        app.composer_draft(second).unwrap().as_deref(),
        Some("second unsent text")
    );
}

#[test]
fn temporary_drafts_are_session_only_and_do_not_create_sqlite_rows() {
    let (path, _cleanup) = temporary_database();
    let (mut app, id) = {
        let mut app = AppCore::open(&path).unwrap();
        let conversation = app.create_conversation("temporary").unwrap();
        app.set_conversation_sync_policy(conversation.id, SyncPolicy::Temporary, None)
            .unwrap();
        app.save_composer_draft(conversation.id, "memory-only draft")
            .unwrap();
        (app, conversation.id)
    };

    assert_eq!(
        app.composer_draft(id).unwrap().as_deref(),
        Some("memory-only draft")
    );
    let repository = SqliteRepository::open(&path).unwrap();
    assert!(repository.load_conversation(id).unwrap().is_none());
    assert_eq!(repository.load_composer_draft(id).unwrap(), None);
    app.clear_composer_draft(ConversationId(id.0)).unwrap();
    assert_eq!(app.composer_draft(id).unwrap(), None);
}

#[test]
fn unsent_composer_draft_is_excluded_from_openwebui_chat_payload() {
    let (path, _cleanup) = temporary_database();
    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.create_conversation("draft privacy").unwrap();
    app.append_message(
        &mut conversation,
        None,
        MessageRole::User,
        vec![ContentBlock::Text("sent message".into())],
        None,
        None,
    )
    .unwrap();
    app.save_composer_draft(conversation.id, "distinct unsent secret draft")
        .unwrap();

    let persisted = app.load_conversation(conversation.id).unwrap().unwrap();
    let payload = to_openwebui_chat(&persisted, "test-model", &Default::default()).unwrap();
    let serialized = serde_json::to_string(&payload).unwrap();

    assert!(serialized.contains("sent message"));
    assert!(!serialized.contains("distinct unsent secret draft"));
}
