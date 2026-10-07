use conversation_model::{Conversation, SyncPolicy};
use omarchy_owui_storage::{SqliteRepository, SyncObjectType, SyncOperation, SyncQueueState};
use uuid::Uuid;

#[test]
fn sync_queue_recovers_expired_leases_and_honors_retry_times() {
    let mut repo = SqliteRepository::open_in_memory().unwrap();
    let conversation_id = Uuid::new_v4().to_string();
    let queued = repo
        .enqueue_sync(
            "instance-a",
            SyncObjectType::Conversation,
            &conversation_id,
            SyncOperation::Upsert,
            0,
        )
        .unwrap();

    let first_claim = repo.claim_next_sync("instance-a", 0, 100).unwrap().unwrap();
    assert_eq!(first_claim.id, queued.id);
    assert_eq!(first_claim.attempt_count, 1);
    assert_eq!(first_claim.state, SyncQueueState::Processing);
    assert!(repo
        .claim_next_sync("instance-a", 50, 100)
        .unwrap()
        .is_none());

    let recovered = repo
        .claim_next_sync("instance-a", 100, 100)
        .unwrap()
        .unwrap();
    assert_eq!(recovered.attempt_count, 2);
    assert!(repo
        .schedule_sync_retry(&recovered, 500, "temporary network failure")
        .unwrap());
    assert!(repo
        .claim_next_sync("instance-a", 499, 100)
        .unwrap()
        .is_none());
    let retried = repo
        .claim_next_sync("instance-a", 500, 100)
        .unwrap()
        .unwrap();
    assert_eq!(retried.attempt_count, 3);
    assert!(repo.mark_sync_completed(&retried).unwrap());
    assert_eq!(
        repo.load_sync_item(retried.id).unwrap().unwrap().state,
        SyncQueueState::Completed
    );
}

#[test]
fn expired_worker_cannot_complete_after_a_new_lease_claims_the_item() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let first = repository
        .enqueue_sync(
            "instance-a",
            SyncObjectType::Conversation,
            &Uuid::new_v4().to_string(),
            SyncOperation::Upsert,
            0,
        )
        .unwrap();
    let expired_lease = repository
        .claim_next_sync("instance-a", 0, 100)
        .unwrap()
        .unwrap();
    let current_lease = repository
        .claim_next_sync("instance-a", 100, 100)
        .unwrap()
        .unwrap();

    assert_eq!(expired_lease.id, first.id);
    assert_ne!(expired_lease.lease_until_ms, current_lease.lease_until_ms);
    assert!(!repository.mark_sync_completed(&expired_lease).unwrap());
    assert!(repository.mark_sync_completed(&current_lease).unwrap());
}

#[test]
fn stale_worker_cannot_complete_a_newer_generation_and_conflict_can_be_requeued() {
    let mut repo = SqliteRepository::open_in_memory().unwrap();
    let object_id = Uuid::new_v4().to_string();
    let queued = repo
        .enqueue_sync(
            "instance-a",
            SyncObjectType::Conversation,
            &object_id,
            SyncOperation::Upsert,
            0,
        )
        .unwrap();
    let old_claim = repo.claim_next_sync("instance-a", 0, 100).unwrap().unwrap();

    let newer = repo
        .enqueue_sync(
            "instance-a",
            SyncObjectType::Conversation,
            &object_id,
            SyncOperation::Upsert,
            1,
        )
        .unwrap();
    assert_eq!(newer.id, queued.id);
    assert!(newer.generation > old_claim.generation);
    assert!(!repo.mark_sync_completed(&old_claim).unwrap());
    let current = repo.claim_next_sync("instance-a", 1, 100).unwrap().unwrap();
    assert!(repo
        .mark_sync_conflict(&current, "remote object changed")
        .unwrap());
    let conflict = repo.load_sync_item(current.id).unwrap().unwrap();
    assert_eq!(conflict.state, SyncQueueState::Conflict);

    let requeued = repo
        .enqueue_sync(
            "instance-a",
            SyncObjectType::Conversation,
            &object_id,
            SyncOperation::Upsert,
            2,
        )
        .unwrap();
    assert_eq!(requeued.state, SyncQueueState::Pending);
    assert_eq!(requeued.attempt_count, 0);
    assert!(requeued.last_error.is_none());
}

#[test]
fn ordinary_conversation_edit_does_not_clear_a_sync_conflict() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let mut conversation = Conversation::new("Before conflict");
    conversation.sync_policy = SyncPolicy::Synced;
    conversation.sync_instance_id = Some("instance-a".into());
    let queued = repository
        .save_conversation_and_enqueue_sync(&conversation, "instance-a", 0)
        .unwrap();
    let claimed = repository
        .claim_next_sync("instance-a", 0, 100)
        .unwrap()
        .unwrap();
    assert_eq!(claimed.id, queued.id);
    assert!(repository
        .mark_sync_conflict(&claimed, "remote object changed")
        .unwrap());

    conversation.title = "Edited while conflicted".into();
    let updated = repository
        .save_conversation_and_enqueue_sync(&conversation, "instance-a", 1)
        .unwrap();

    assert_eq!(updated.state, SyncQueueState::Conflict);
    assert_eq!(updated.last_error.as_deref(), Some("remote object changed"));
    assert!(repository
        .claim_next_sync("instance-a", 2, 100)
        .unwrap()
        .is_none());
    assert_eq!(
        repository
            .load_conversation(conversation.id)
            .unwrap()
            .unwrap()
            .title,
        "Edited while conflicted"
    );
}

#[test]
fn sync_queue_identity_is_scoped_by_backend_instance() {
    let mut repo = SqliteRepository::open_in_memory().unwrap();
    let object_id = Uuid::new_v4().to_string();
    let first = repo
        .enqueue_sync(
            "instance-a",
            SyncObjectType::Conversation,
            &object_id,
            SyncOperation::Upsert,
            0,
        )
        .unwrap();
    let second = repo
        .enqueue_sync(
            "instance-b",
            SyncObjectType::Conversation,
            &object_id,
            SyncOperation::Upsert,
            0,
        )
        .unwrap();

    assert_ne!(first.id, second.id);
    assert!(repo
        .claim_next_sync("instance-a", 0, 100)
        .unwrap()
        .is_some());
    assert!(repo
        .claim_next_sync("instance-b", 0, 100)
        .unwrap()
        .is_some());
}
