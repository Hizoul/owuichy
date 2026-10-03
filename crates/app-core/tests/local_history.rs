use conversation_model::{ContentBlock, ConversationId, MessageRole};
use omarchy_owui_app_core::AppCore;
use std::path::PathBuf;
use uuid::Uuid;

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn local_conversation_survives_app_core_reopen() {
    let path = std::env::temp_dir().join(format!("omarchy-core-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());

    let id: ConversationId = {
        let mut app = AppCore::open(&path).unwrap();
        app.create_conversation("Local-first chat").unwrap().id
    };

    let app = AppCore::open(&path).unwrap();
    let listed = app.list_conversations(10).unwrap();
    let loaded = app.load_conversation(id).unwrap().unwrap();

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);
    assert_eq!(loaded.title, "Local-first chat");
}

#[test]
fn app_core_appends_turn_messages_to_local_history() {
    let path = std::env::temp_dir().join(format!("omarchy-turn-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.create_conversation("Turn persistence").unwrap();
    let user = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let assistant = app
        .append_message(
            &mut conversation,
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Answer".into())],
            Some("openai-compatible".into()),
            Some("test-model".into()),
        )
        .unwrap();
    drop(app);

    let app = AppCore::open(&path).unwrap();
    let loaded = app.load_conversation(conversation.id).unwrap().unwrap();

    assert_eq!(loaded.messages.len(), 2);
    assert_eq!(loaded.messages[0].parent_id, None);
    assert_eq!(loaded.messages[1].parent_id, Some(user));
    assert_eq!(loaded.active_message_id, Some(assistant));
}

#[test]
fn app_core_updates_streaming_content_in_place() {
    let path = std::env::temp_dir().join(format!("omarchy-update-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.create_conversation("Streaming persistence").unwrap();
    let user = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let assistant = app
        .append_message(
            &mut conversation,
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text(String::new())],
            Some("openai-compatible".into()),
            Some("test-model".into()),
        )
        .unwrap();
    let updated_at = conversation.updated_at_ms + 1;

    app.update_message_content(
        &mut conversation,
        assistant,
        vec![ContentBlock::Text("partial response".into())],
        updated_at,
    )
    .unwrap();
    drop(app);

    let app = AppCore::open(&path).unwrap();
    let loaded = app.load_conversation(conversation.id).unwrap().unwrap();

    assert_eq!(loaded.messages.len(), 2);
    assert_eq!(loaded.messages[1].id, assistant);
    assert_eq!(
        loaded.messages[1].content_blocks,
        vec![ContentBlock::Text("partial response".into())]
    );
    assert_eq!(loaded.updated_at_ms, updated_at);
}
