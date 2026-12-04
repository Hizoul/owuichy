use conversation_model::Conversation;
use owuichy_storage::{SqliteRepository, StorageError};

#[test]
fn unattached_conversation_cannot_enter_sync_queue() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let conversation = Conversation::new("Not attached to a server");

    let error = repository
        .save_conversation_and_enqueue_sync(&conversation, "instance-1", 100)
        .unwrap_err();

    assert!(matches!(error, StorageError::SyncInstanceMismatch));
    assert!(repository
        .load_conversation(conversation.id)
        .unwrap()
        .is_none());
}
