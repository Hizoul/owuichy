use conversation_model::{Conversation, SyncPolicy};
use omarchy_owui_storage::{SqliteRepository, SyncObjectType};

#[test]
fn deleting_conversation_removes_local_history_and_queued_upload_atomically() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let mut conversation = Conversation::new("Remove from disk");
    conversation.sync_policy = SyncPolicy::Synced;
    conversation.sync_instance_id = Some("instance-a".into());
    conversation
        .remote_mappings
        .insert("instance-a".into(), "remote-chat".into());
    repository
        .save_conversation_and_enqueue_sync(&conversation, "instance-a", 1_700_000_000_000)
        .unwrap();

    repository.delete_conversation(conversation.id).unwrap();

    assert!(repository
        .load_conversation(conversation.id)
        .unwrap()
        .is_none());
    assert!(repository
        .list_sync_items_for_object(
            "instance-a",
            SyncObjectType::Conversation,
            &conversation.id.to_string(),
        )
        .unwrap()
        .is_empty());
}
