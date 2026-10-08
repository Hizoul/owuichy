use conversation_model::{Conversation, SyncPolicy};
use omarchy_owui_storage::{SqliteRepository, SyncObjectType, SyncOperation, SyncQueueState};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use uuid::Uuid;

const RESTART_DB_ENV: &str = "OMARCHY_OWUI_SYNC_RESTART_DB";
const RESTART_READY_ENV: &str = "OMARCHY_OWUI_SYNC_RESTART_READY";

struct ChildProcess(std::process::Child);

impl Drop for ChildProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn sync_worker_child_holds_a_lease_until_killed() {
    let (Ok(database_path), Ok(ready_path)) = (
        std::env::var(RESTART_DB_ENV),
        std::env::var(RESTART_READY_ENV),
    ) else {
        return;
    };
    let mut repository = SqliteRepository::open(database_path).unwrap();
    let claimed = repository
        .claim_next_sync("instance-a", 0, 100)
        .unwrap()
        .expect("child should claim queued sync work");
    assert_eq!(claimed.state, SyncQueueState::Processing);
    std::fs::write(ready_path, b"claimed").unwrap();
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

struct TemporaryDatabase(PathBuf);

impl TemporaryDatabase {
    fn new() -> Self {
        let directory = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        Self(directory.join(format!("omarchy-remote-delete-{}.sqlite3", Uuid::new_v4())))
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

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
fn remote_create_started_marker_survives_reenqueue_and_lease_recovery() {
    let mut repo = SqliteRepository::open_in_memory().unwrap();
    let queued = repo
        .enqueue_sync(
            "instance-a",
            SyncObjectType::Conversation,
            "conversation-a",
            SyncOperation::Upsert,
            0,
        )
        .unwrap();
    let claimed = repo.claim_next_sync("instance-a", 0, 10).unwrap().unwrap();
    assert!(!repo.remote_create_started(queued.id).unwrap());
    assert!(repo.mark_remote_create_started(&claimed).unwrap());

    let edited = repo
        .enqueue_sync(
            "instance-a",
            SyncObjectType::Conversation,
            "conversation-a",
            SyncOperation::Upsert,
            1,
        )
        .unwrap();
    assert_eq!(edited.id, queued.id);
    assert!(repo.remote_create_started(edited.id).unwrap());
    let reclaimed = repo.claim_next_sync("instance-a", 1, 10).unwrap().unwrap();
    assert!(repo.remote_create_started(reclaimed.id).unwrap());
    assert!(repo.mark_sync_completed(&reclaimed).unwrap());
    assert!(!repo.remote_create_started(reclaimed.id).unwrap());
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
fn sync_queue_recovers_a_lease_after_worker_process_is_killed_and_database_reopens() {
    let database = TemporaryDatabase::new();
    let ready_path = database.path().with_extension("ready");
    let object_id = Uuid::new_v4().to_string();
    {
        let mut repository = SqliteRepository::open(database.path()).unwrap();
        repository
            .enqueue_sync(
                "instance-a",
                SyncObjectType::Conversation,
                &object_id,
                SyncOperation::Upsert,
                0,
            )
            .unwrap();
    }

    let mut worker = ChildProcess(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "sync_worker_child_holds_a_lease_until_killed",
                "--nocapture",
            ])
            .env(RESTART_DB_ENV, database.path())
            .env(RESTART_READY_ENV, &ready_path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready_path.exists() && Instant::now() < deadline {
        if let Some(status) = worker.0.try_wait().unwrap() {
            panic!("sync worker exited before claiming its lease: {status}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        ready_path.exists(),
        "child worker should claim the queue item"
    );
    worker.0.kill().unwrap();
    let status = worker.0.wait().unwrap();
    assert!(
        !status.success(),
        "child worker should be terminated abruptly"
    );

    let mut restarted = SqliteRepository::open(database.path()).unwrap();
    assert!(restarted
        .claim_next_sync("instance-a", 99, 100)
        .unwrap()
        .is_none());
    let recovered = restarted
        .claim_next_sync("instance-a", 100, 100)
        .unwrap()
        .expect("restarted worker should reclaim the expired lease");
    assert_eq!(recovered.object_id, object_id);
    assert_eq!(recovered.attempt_count, 2);
    assert_eq!(recovered.state, SyncQueueState::Processing);
    assert!(restarted.mark_sync_completed(&recovered).unwrap());
    let _ = std::fs::remove_file(ready_path);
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

#[test]
fn confirmed_remote_deletion_blocks_sync_and_survives_repository_reopen() {
    let database = TemporaryDatabase::new();
    let conversation_id;
    {
        let mut repository = SqliteRepository::open(database.path()).unwrap();
        let mut conversation = Conversation::new("Deleted remotely");
        conversation.sync_policy = SyncPolicy::Synced;
        conversation.sync_instance_id = Some("instance-a".into());
        conversation
            .remote_mappings
            .insert("instance-a".into(), "remote-chat-1".into());
        conversation_id = conversation.id;
        repository
            .save_conversation_and_enqueue_sync(&conversation, "instance-a", 1)
            .unwrap();

        repository
            .record_incoming_remote_deletion("instance-a", conversation.id, "remote-chat-1", 10)
            .unwrap();
        let queued = repository
            .enqueue_sync(
                "instance-a",
                SyncObjectType::Conversation,
                &conversation.id.to_string(),
                SyncOperation::Upsert,
                11,
            )
            .unwrap();
        conversation.title = "Local edit retained".into();
        repository.save_conversation(&conversation).unwrap();

        assert_eq!(queued.state, SyncQueueState::Conflict);
        assert_eq!(
            queued.last_error.as_deref(),
            Some("Remote chat was deleted; restore or remove the local copy")
        );
        assert!(repository
            .claim_next_sync("instance-a", 100, 100)
            .unwrap()
            .is_none());
    }

    let repository = SqliteRepository::open(database.path()).unwrap();
    assert_eq!(
        repository
            .load_incoming_remote_deletion("instance-a", conversation_id)
            .unwrap()
            .unwrap()
            .remote_chat_id,
        "remote-chat-1"
    );
    assert_eq!(
        repository
            .load_conversation(conversation_id)
            .unwrap()
            .unwrap()
            .title,
        "Local edit retained"
    );
}

#[test]
fn incoming_deletion_prevents_atomic_conversation_and_base_commit() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let mut conversation = Conversation::new("Original title");
    conversation.sync_policy = SyncPolicy::Synced;
    conversation.sync_instance_id = Some("instance-a".into());
    conversation
        .remote_mappings
        .insert("instance-a".into(), "remote-chat-1".into());
    repository.save_conversation(&conversation).unwrap();
    repository
        .save_sync_base("instance-a", conversation.id, "{\"version\":1}", 1)
        .unwrap();
    repository
        .record_incoming_remote_deletion("instance-a", conversation.id, "remote-chat-1", 2)
        .unwrap();

    conversation.title = "Must not commit".into();
    let committed = repository
        .save_conversation_and_sync_base_if_not_deleted(
            &conversation,
            "instance-a",
            "{\"version\":2}",
            3,
        )
        .unwrap();

    assert!(!committed);
    assert_eq!(
        repository
            .load_conversation(conversation.id)
            .unwrap()
            .unwrap()
            .title,
        "Original title"
    );
    assert_eq!(
        repository
            .load_sync_base("instance-a", conversation.id)
            .unwrap()
            .unwrap(),
        ("{\"version\":1}".into(), 1)
    );
}

#[test]
fn reappearance_clears_deletion_and_requeues_in_one_transaction() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let mut conversation = Conversation::new("Reappeared chat");
    conversation.sync_policy = SyncPolicy::Synced;
    conversation.sync_instance_id = Some("instance-a".into());
    conversation
        .remote_mappings
        .insert("instance-a".into(), "remote-chat-1".into());
    repository
        .save_conversation_and_enqueue_sync(&conversation, "instance-a", 1)
        .unwrap();
    repository
        .record_incoming_remote_deletion("instance-a", conversation.id, "remote-chat-1", 2)
        .unwrap();

    let queued = repository
        .clear_incoming_remote_deletion_and_enqueue_sync("instance-a", conversation.id, 3)
        .unwrap();

    assert_eq!(queued.state, SyncQueueState::Pending);
    assert!(repository
        .load_incoming_remote_deletion("instance-a", conversation.id)
        .unwrap()
        .is_none());
}
