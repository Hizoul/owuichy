use conversation_model::{ContentBlock, Conversation, MessageRole};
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

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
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
