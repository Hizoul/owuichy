use conversation_model::{Conversation, SyncPolicy};
use omarchy_owui_storage::{SqliteRepository, SyncObjectType};

#[test]
fn conversation_save_and_sync_enqueue_are_one_transaction() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let mut first = Conversation::new("First");
    first.sync_policy = SyncPolicy::Synced;
    first.sync_instance_id = Some("instance-a".into());
    first
        .remote_mappings
        .insert("instance-a".into(), "remote-chat".into());
    repository
        .save_conversation_and_enqueue_sync(&first, "instance-a", 1_700_000_000_000)
        .unwrap();

    let mut duplicate = Conversation::new("Duplicate");
    duplicate.sync_policy = SyncPolicy::Synced;
    duplicate.sync_instance_id = Some("instance-a".into());
    duplicate
        .remote_mappings
        .insert("instance-a".into(), "remote-chat".into());
    let duplicate_id = duplicate.id;
    let result =
        repository.save_conversation_and_enqueue_sync(&duplicate, "instance-a", 1_700_000_000_001);

    assert!(result.is_err());
    assert!(repository
        .load_conversation(duplicate_id)
        .unwrap()
        .is_none());
    assert!(repository
        .list_sync_items_for_object(
            "instance-a",
            SyncObjectType::Conversation,
            &duplicate_id.to_string(),
        )
        .unwrap()
        .is_empty());
    assert_eq!(
        repository
            .list_sync_items_for_object(
                "instance-a",
                SyncObjectType::Conversation,
                &first.id.to_string(),
            )
            .unwrap()
            .len(),
        1
    );
}
