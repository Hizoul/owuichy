use conversation_model::{Conversation, SyncPolicy};
use omarchy_owui_storage::{SqliteRepository, StorageError};

#[test]
fn synced_conversation_requires_a_selected_instance() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let mut conversation = Conversation::new("Unbound");
    conversation.sync_policy = SyncPolicy::Synced;

    let error = repository.save_conversation(&conversation).unwrap_err();

    assert!(matches!(error, StorageError::SyncedPolicyRequiresInstance));
    assert!(repository
        .load_conversation(conversation.id)
        .unwrap()
        .is_none());
}

#[test]
fn local_only_conversation_cannot_enter_sync_queue() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let conversation = Conversation::new("Never upload");

    let error = repository
        .save_conversation_and_enqueue_sync(&conversation, "instance-1", 100)
        .unwrap_err();

    assert!(matches!(error, StorageError::SyncPolicyDoesNotAllowUpload));
    assert!(repository
        .load_conversation(conversation.id)
        .unwrap()
        .is_none());
}
