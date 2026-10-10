use conversation_model::{Conversation, ConversationId, SyncPolicy};
use omarchy_owui_storage::{SqliteRepository, SyncObjectType, SyncOperation, SyncQueueState};
use rusqlite::{params, types::Value, Connection};
use uuid::Uuid;

const LEGACY_DDL: &str = include_str!("fixtures/legacy-queue-39a8b26.sql");
const BACKEND: &str = "instance.with\"quoted-key";
const REVIEW_ERROR: &str =
    "Legacy remote chat creation outcome is unknown; check Open WebUI before explicitly resolving";

#[test]
fn legacy_quarantine_update_failure_rolls_back_column_and_rows() {
    let fixture = Fixture::new();
    let connection = Connection::open(&fixture.0).unwrap();
    let before = projection(&connection, "SELECT * FROM sync_queue ORDER BY id");
    connection
        .execute_batch(
            "CREATE TRIGGER fail_quarantine BEFORE UPDATE ON sync_queue
         WHEN new.object_id = '00000000-0000-0000-0000-000000000067'
         BEGIN SELECT RAISE(ABORT, 'injected quarantine failure'); END;",
        )
        .unwrap();
    drop(connection);
    let error = SqliteRepository::open(&fixture.0)
        .err()
        .expect("migration must fail closed");
    assert!(error.to_string().contains("injected quarantine failure"));
    let connection = Connection::open(&fixture.0).unwrap();
    assert_eq!(
        projection(&connection, "SELECT * FROM sync_queue ORDER BY id"),
        before
    );
    let has_marker: bool = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('sync_queue')
         WHERE name = 'remote_create_started')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!has_marker, "failed migration must remain retryable");
    connection
        .execute_batch("DROP TRIGGER fail_quarantine")
        .unwrap();
    drop(connection);
    let repo = SqliteRepository::open(&fixture.0).unwrap();
    assert_eq!(
        repo.load_sync_item(queue_id(0)).unwrap().unwrap().state,
        SyncQueueState::Conflict
    );
}

#[test]
fn legacy_quarantine_concurrent_opens_classify_only_once() {
    let fixture = Fixture::new();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let path = fixture.0.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                let repo = SqliteRepository::open(path).unwrap();
                let item = repo.load_sync_item(queue_id(0)).unwrap().unwrap();
                assert_eq!(item.state, SyncQueueState::Conflict);
                assert_eq!(item.generation, 8);
                assert!(repo.remote_create_started(item.id).unwrap());
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
}

#[test]
fn legacy_quarantine_malformed_mapping_fails_closed_without_marker() {
    let fixture = Fixture::new();
    let connection = Connection::open(&fixture.0).unwrap();
    connection
        .execute(
            "UPDATE conversations SET remote_mappings_json = 'not-json' WHERE id = ?1",
            [object_id(0).to_string()],
        )
        .unwrap();
    let before = projection(&connection, "SELECT * FROM sync_queue ORDER BY id");
    drop(connection);
    assert!(SqliteRepository::open(&fixture.0).is_err());
    let connection = Connection::open(&fixture.0).unwrap();
    assert_eq!(
        projection(&connection, "SELECT * FROM sync_queue ORDER BY id"),
        before
    );
}

struct Fixture(std::path::PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("legacy-queue-{}.sqlite3", Uuid::new_v4()));
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(LEGACY_DDL).unwrap();
        // Pending/zero attempts is not evidence of no prior create: old re-enqueue reset it.
        for (index, state) in [
            "pending",
            "processing",
            "processing",
            "error",
            "completed",
            "conflict",
        ]
        .into_iter()
        .enumerate()
        {
            seed(
                &connection,
                index,
                BACKEND,
                "conversation",
                "upsert",
                state,
                "{}",
            );
        }
        seed(
            &connection,
            6,
            BACKEND,
            "conversation",
            "upsert",
            "pending",
            &serde_json::json!({BACKEND: "known-remote"}).to_string(),
        );
        seed(
            &connection,
            7,
            BACKEND,
            "message",
            "upsert",
            "pending",
            "{}",
        );
        seed(
            &connection,
            8,
            BACKEND,
            "conversation",
            "delete",
            "pending",
            "{}",
        );
        // A mapping to a different instance does not disambiguate this backend's create.
        seed(
            &connection,
            9,
            BACKEND,
            "conversation",
            "upsert",
            "pending",
            r#"{"other-instance":"other-remote"}"#,
        );
        // Queue schema has no conversation FK: orphaned upserts also fail closed.
        seed(
            &connection,
            10,
            BACKEND,
            "conversation",
            "upsert",
            "pending",
            "{}",
        );
        connection
            .execute(
                "DELETE FROM conversations WHERE id = ?1",
                [object_id(10).to_string()],
            )
            .unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn object_id(index: usize) -> ConversationId {
    ConversationId(Uuid::from_u128(100 + index as u128))
}
fn queue_id(index: usize) -> Uuid {
    Uuid::from_u128(200 + index as u128)
}
fn seed(
    connection: &Connection,
    index: usize,
    backend: &str,
    object_type: &str,
    operation: &str,
    state: &str,
    mappings: &str,
) {
    connection
        .execute(
            "INSERT INTO conversations (id, title, created_at_ms, updated_at_ms,
         remote_mappings_json, sync_policy, sync_instance_id)
         VALUES (?1, 'legacy', 11, 22, ?2, 'synced', ?3)",
            params![object_id(index).to_string(), mappings, backend],
        )
        .unwrap();
    connection.execute(
        "INSERT INTO sync_queue (id, backend, object_type, object_id, operation,
         created_at_ms, attempt_count, next_attempt_at_ms, last_error, state, generation, lease_until_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, 30, ?6, 40, 'old safe error', ?7, 7, ?8)",
        params![queue_id(index).to_string(), backend, object_type, object_id(index).to_string(),
                operation, if index == 0 { 0 } else { 3 }, state,
                if index == 1 { Some(50) } else if index == 2 { Some(50_000) } else { None }],
    ).unwrap();
    connection
        .execute(
            "INSERT INTO sync_bases VALUES (?1, ?2, '{\"opaque\":true}', 17)",
            params![backend, object_id(index).to_string()],
        )
        .unwrap();
}

fn projection(connection: &Connection, query: &str) -> Vec<Vec<Value>> {
    let mut statement = connection.prepare(query).unwrap();
    let count = statement.column_count();
    statement
        .query_map([], |row| (0..count).map(|i| row.get(i)).collect())
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn legacy_unmapped_upserts_are_quarantined_and_require_explicit_resolution() {
    let fixture = Fixture::new();
    let connection = Connection::open(&fixture.0).unwrap();
    let preserved_query = "SELECT id, backend, object_type, object_id, operation,
        created_at_ms, attempt_count, next_attempt_at_ms FROM sync_queue ORDER BY id";
    let preserved = projection(&connection, preserved_query);
    let conversations = projection(&connection, "SELECT * FROM conversations ORDER BY id");
    let bases = projection(
        &connection,
        "SELECT * FROM sync_bases ORDER BY conversation_id",
    );
    let unaffected_query = "SELECT * FROM sync_queue WHERE object_type = 'message'
        OR operation = 'delete' OR object_id = '00000000-0000-0000-0000-00000000006a' ORDER BY id";
    let unaffected = projection(&connection, unaffected_query);
    drop(connection);

    let mut repo = SqliteRepository::open(&fixture.0).unwrap();
    for index in [0, 1, 2, 3, 4, 5, 9, 10] {
        let item = repo.load_sync_item(queue_id(index)).unwrap().unwrap();
        assert_eq!(item.state, SyncQueueState::Conflict, "legacy row {index}");
        assert!(repo.remote_create_started(item.id).unwrap());
        assert_eq!(item.last_error.as_deref(), Some(REVIEW_ERROR));
        assert_eq!(item.lease_until_ms, None);
        assert_eq!(item.generation, 8);
        let mut stale_claim = item;
        stale_claim.generation = 7;
        stale_claim.lease_until_ms = Some(50);
        assert!(!repo
            .schedule_sync_retry(&stale_claim, 60, "stale retry")
            .unwrap());
        assert!(!repo.mark_sync_completed(&stale_claim).unwrap());
    }
    for index in [6, 7, 8] {
        let item = repo.load_sync_item(queue_id(index)).unwrap().unwrap();
        assert_eq!(item.state, SyncQueueState::Pending);
        assert!(!repo.remote_create_started(item.id).unwrap());
    }
    let connection = Connection::open(&fixture.0).unwrap();
    assert_eq!(projection(&connection, preserved_query), preserved);
    assert_eq!(
        projection(&connection, "SELECT * FROM conversations ORDER BY id"),
        conversations
    );
    assert_eq!(
        projection(
            &connection,
            "SELECT * FROM sync_bases ORDER BY conversation_id"
        ),
        bases
    );
    // Only the new marker is added to non-target rows; all old columns are untouched.
    let after = projection(&connection, unaffected_query);
    assert_eq!(after.len(), unaffected.len(), "unaffected queue rows");
    for (old, new) in unaffected.iter().zip(after) {
        assert_eq!(&new[..old.len()], old);
        assert_eq!(new.last(), Some(&Value::Integer(0)));
    }
    drop(connection);
    drop(repo);
    let mut repo = SqliteRepository::open(&fixture.0).unwrap();
    assert_eq!(
        repo.load_sync_item(queue_id(0))
            .unwrap()
            .unwrap()
            .generation,
        8
    );
    let mut claimable = Vec::new();
    while let Some(item) = repo.claim_next_sync(BACKEND, 60_000, 10).unwrap() {
        claimable.push(item.id);
        assert!(repo.mark_sync_completed(&item).unwrap());
    }
    claimable.sort();
    assert_eq!(claimable, vec![queue_id(6), queue_id(7), queue_id(8)]);
    let queued = repo
        .enqueue_sync(
            BACKEND,
            SyncObjectType::Conversation,
            &object_id(0).to_string(),
            SyncOperation::Upsert,
            70,
        )
        .unwrap();
    assert_eq!(queued.state, SyncQueueState::Conflict);
    assert_eq!(queued.last_error.as_deref(), Some(REVIEW_ERROR));
    assert!(repo.remote_create_started(queued.id).unwrap());
    let mut conversation = repo.load_conversation(object_id(0)).unwrap().unwrap();
    conversation.title = "ordinary local edit".into();
    let edited = repo
        .save_conversation_and_enqueue_sync(&conversation, BACKEND, 80)
        .unwrap();
    assert_eq!(edited.state, SyncQueueState::Conflict);
    assert!(repo.remote_create_started(edited.id).unwrap());

    let mut fresh = Conversation::new("post-upgrade");
    fresh.sync_policy = SyncPolicy::Synced;
    fresh.sync_instance_id = Some(BACKEND.into());
    let queued = repo
        .save_conversation_and_enqueue_sync(&fresh, BACKEND, 90)
        .unwrap();
    assert_eq!(queued.state, SyncQueueState::Pending);
    assert!(!repo.remote_create_started(queued.id).unwrap());
    drop(repo);
    let mut repo = SqliteRepository::open(&fixture.0).unwrap();
    assert_eq!(
        repo.load_sync_item(queued.id).unwrap().unwrap().state,
        SyncQueueState::Pending
    );
    // Existing explicit resolution authorizes a new remote copy, not adoption of an unknown ID.
    let resolved = repo
        .save_conversation_and_resolve_sync_conflict(&conversation, BACKEND, 100)
        .unwrap();
    assert_eq!(resolved.state, SyncQueueState::Pending);
    assert!(!repo.remote_create_started(resolved.id).unwrap());
    assert!(repo
        .load_conversation(conversation.id)
        .unwrap()
        .unwrap()
        .remote_mappings
        .is_empty());
}
