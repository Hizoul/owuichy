use omarchy_owui_storage::{SqliteRepository, SyncObjectType, SyncOperation, SyncQueueState};
use uuid::Uuid;

struct DbFile(std::path::PathBuf);

impl Drop for DbFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn pending_sync_item_survives_repository_restart() {
    let path = std::env::temp_dir().join(format!("omarchy-sync-outbox-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = DbFile(path.clone());
    let object_id = Uuid::new_v4().to_string();

    let queued = {
        let mut repository = SqliteRepository::open(&path).unwrap();
        repository
            .enqueue_sync(
                "openwebui-instance-a",
                SyncObjectType::Conversation,
                &object_id,
                SyncOperation::Upsert,
                1_700_000_000_000,
            )
            .unwrap()
    };

    let repository = SqliteRepository::open(&path).unwrap();
    let restored = repository.load_sync_item(queued.id).unwrap().unwrap();

    assert_eq!(restored, queued);
    assert_eq!(restored.state, SyncQueueState::Pending);
}
