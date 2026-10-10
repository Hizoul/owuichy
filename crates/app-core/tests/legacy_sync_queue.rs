use conversation_model::ConversationId;
use omarchy_owui_app_core::{AppCore, AppCoreError};
use omarchy_owui_storage::SyncQueueState;
use rusqlite::{params, Connection};
use std::net::TcpListener;
use std::path::PathBuf;
use uuid::Uuid;

struct TestDatabase(PathBuf);
impl Drop for TestDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[tokio::test]
async fn migrated_legacy_unmapped_work_never_enters_upload_or_contacts_server() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let instance_id = Uuid::new_v4();
    let file = TestDatabase(
        std::env::temp_dir().join(format!("legacy-no-create-{}.sqlite3", Uuid::new_v4())),
    );
    let connection = Connection::open(&file.0).unwrap();
    connection
        .execute_batch(include_str!(
            "../../storage/tests/fixtures/legacy-queue-39a8b26.sql"
        ))
        .unwrap();
    connection
        .pragma_update(None, "foreign_keys", "ON")
        .unwrap();
    connection.execute(
        "INSERT INTO openwebui_instances (id,name,base_url,auth_mode,credential_id,created_at_ms,updated_at_ms) VALUES (?1,'Synthetic legacy instance',?2,'api_key',?3,1,2)",
        params![instance_id.to_string(), format!("http://{}", listener.local_addr().unwrap()), Uuid::new_v4().to_string()],
    ).unwrap();
    let mut ids = Vec::new();
    for (index, state) in ["pending", "processing", "error"].into_iter().enumerate() {
        let id = ConversationId(Uuid::new_v4());
        connection.execute(
            "INSERT INTO conversations (id,title,created_at_ms,updated_at_ms,remote_mappings_json,sync_policy,sync_instance_id) VALUES (?1,'Preserved legacy chat',10,20,'{}','synced',?2)",
            params![id.to_string(), instance_id.to_string()],
        ).unwrap();
        connection.execute(
            "INSERT INTO messages (conversation_id,message_id,role_json,timestamp_ms,content_blocks_json,metadata_json,remote_mappings_json) VALUES (?1,?2,'\"user\"',11,'[{\"type\":\"text\",\"value\":\"Preserve this legacy prompt\"}]','{}','{}')",
            params![id.to_string(), Uuid::new_v4().to_string()],
        ).unwrap();
        connection.execute(
            "INSERT INTO sync_queue (id,backend,object_type,object_id,operation,created_at_ms,attempt_count,next_attempt_at_ms,state,generation,lease_until_ms) VALUES (?1,?2,'conversation',?3,'upsert',1,0,0,?4,7,?5)",
            params![Uuid::new_v4().to_string(), instance_id.to_string(), id.to_string(), state, if index == 1 { Some(i64::MAX) } else { None }],
        ).unwrap();
        ids.push(id);
    }
    drop(connection);
    for _ in 0..2 {
        let mut app = AppCore::open(&file.0).unwrap();
        assert!(app
            .process_next_openwebui_sync(instance_id, 30_000)
            .await
            .unwrap()
            .is_none());
        for id in &ids {
            assert!(
                matches!(
                    app.sync_openwebui_conversation(instance_id, *id).await,
                    Err(AppCoreError::AmbiguousRemoteCreate)
                ),
                "direct synchronization must not bypass quarantine"
            );
            let status = app
                .openwebui_sync_status(instance_id, *id)
                .unwrap()
                .unwrap();
            assert_eq!(status.state, SyncQueueState::Conflict);
            assert!(status
                .last_error
                .unwrap()
                .contains("Legacy remote chat creation outcome is unknown"));
            let chat = app.load_conversation(*id).unwrap().unwrap();
            assert!(chat.remote_mappings.is_empty());
            assert_eq!(chat.messages.len(), 1);
            app.rename_conversation(*id, "Ordinary edit must not authorize replay")
                .unwrap();
            app.enqueue_openwebui_sync(instance_id, *id).unwrap();
        }
        assert!(app
            .process_next_openwebui_sync(instance_id, 30_000)
            .await
            .unwrap()
            .is_none());
    }
    // A random credential reference was persisted, not a secret. Returning None
    // proves no item reached credential retrieval/upload; no keyring is required.
    match listener.accept() {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        other => panic!("unexpected contact with legacy upload endpoint: {other:?}"),
    }
}
