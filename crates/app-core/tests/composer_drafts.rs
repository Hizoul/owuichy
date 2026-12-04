use conversation_model::{ContentBlock, MessageRole};
use owuichy_app_core::AppCore;
use owuichy_openwebui_protocol::to_openwebui_chat;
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
