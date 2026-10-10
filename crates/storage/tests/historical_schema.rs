use conversation_model::{ContentBlock, ConversationId, MessageId, MessageRole, SyncPolicy};
use omarchy_owui_storage::SqliteRepository;
use rusqlite::Connection;
use std::path::PathBuf;
use uuid::Uuid;

const FIXTURE: &str = include_str!("fixtures/m1-e425223.sql");
const CHAT: &str = "00000000-0000-4000-8000-000000000001";
const USER: &str = "00000000-0000-4000-8000-000000000002";
const SIBLING: &str = "00000000-0000-4000-8000-000000000003";
const ACTIVE: &str = "00000000-0000-4000-8000-000000000004";
const PROFILE: &str = "00000000-0000-4000-8000-000000000005";

struct TestDatabase(PathBuf);
impl Drop for TestDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn original_projection(connection: &Connection) -> Vec<Vec<String>> {
    [
        "SELECT json_array(id,title,created_at_ms,updated_at_ms,active_message_id,remote_mappings_json) FROM conversations ORDER BY id",
        "SELECT json_array(sequence,conversation_id,message_id,parent_message_id,role_json,timestamp_ms,provider,model,content_blocks_json,metadata_json) FROM messages ORDER BY sequence",
        "SELECT json_array(id,name,base_url,default_model,credential_id,created_at_ms,updated_at_ms) FROM provider_profiles ORDER BY id",
    ]
    .iter()
    .map(|query| {
        connection.prepare(query).unwrap()
            .query_map([], |row| row.get::<_, String>(0)).unwrap()
            .collect::<rusqlite::Result<Vec<_>>>().unwrap()
    })
    .collect()
}

fn assert_integrity(connection: &Connection) {
    let integrity: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    assert!(connection
        .prepare("PRAGMA foreign_key_check")
        .unwrap()
        .query([])
        .unwrap()
        .next()
        .unwrap()
        .is_none());
    let version: String = connection
        .query_row(
            "SELECT value FROM local_schema_metadata WHERE key='search_index_version'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(version, "2");
    let counts: (i64, i64) = connection.query_row("SELECT (SELECT COUNT(*) FROM conversation_title_search), (SELECT COUNT(*) FROM message_search)", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    assert_eq!(counts, (1, 3));
}

#[test]
fn populated_milestone_one_schema_preserves_branches_and_backfills_search() {
    let file = TestDatabase(
        std::env::temp_dir().join(format!("owui-historical-{}.sqlite3", Uuid::new_v4())),
    );
    let connection = Connection::open(&file.0).unwrap();
    connection.execute_batch(FIXTURE).unwrap();
    let original = original_projection(&connection);
    drop(connection);
    let chat = ConversationId(Uuid::parse_str(CHAT).unwrap());
    let user = MessageId(Uuid::parse_str(USER).unwrap());
    let active = MessageId(Uuid::parse_str(ACTIVE).unwrap());

    for _ in 0..2 {
        let repository = SqliteRepository::open(&file.0).unwrap();
        let loaded = repository.load_conversation(chat).unwrap().unwrap();
        assert_eq!(loaded.id, chat);
        assert_eq!(loaded.title, "Heritage title");
        assert_eq!((loaded.created_at_ms, loaded.updated_at_ms), (100, 200));
        assert_eq!(loaded.active_message_id, Some(active));
        assert_eq!(loaded.sync_policy, SyncPolicy::LocalOnly);
        assert_eq!(loaded.sync_instance_id, None);
        assert_eq!(
            loaded.remote_mappings.get("historical-instance").unwrap(),
            "historical-chat"
        );
        assert_eq!(loaded.messages.len(), 3);
        assert_eq!(loaded.messages[0].id, user);
        assert_eq!(loaded.messages[0].role, MessageRole::User);
        assert_eq!(loaded.messages[0].parent_id, None);
        assert_eq!(loaded.messages[1].id.to_string(), SIBLING);
        assert_eq!(loaded.messages[1].parent_id, Some(user));
        assert_eq!(loaded.messages[2].id, active);
        assert_eq!(loaded.messages[2].parent_id, Some(user));
        assert_eq!(
            loaded.messages[1].content_blocks,
            vec![
                ContentBlock::Reasoning("Archived reasoning".into()),
                ContentBlock::Text("Sibling answer".into())
            ]
        );
        assert!(loaded
            .messages
            .iter()
            .all(|message| message.remote_mappings.is_empty()));
        let profile = repository
            .load_provider_profile(Uuid::parse_str(PROFILE).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(profile.name, "Historical provider");
        assert_eq!(profile.base_url, "http://127.0.0.1:9/v1");
        assert_eq!(profile.credential_id, None);
        assert_eq!((profile.created_at_ms, profile.updated_at_ms), (90, 99));
        for query in ["Heritage", "Legacy", "Archived", "Active"] {
            let hits = repository.search_conversations(query, 10).unwrap();
            assert_eq!(hits.len(), 1, "search backfill/reopen for {query}");
            assert_eq!(hits[0].conversation_id, chat);
        }
        let connection = Connection::open(&file.0).unwrap();
        assert_eq!(original_projection(&connection), original);
        assert_integrity(&connection);
    }
    let mut repository = SqliteRepository::open(&file.0).unwrap();
    repository
        .update_message_content(
            chat,
            active,
            vec![ContentBlock::Text("Modernized response".into())],
            300,
        )
        .unwrap();
    assert!(repository
        .search_conversations("Active", 10)
        .unwrap()
        .is_empty());
    assert_eq!(
        repository
            .search_conversations("Modernized", 10)
            .unwrap()
            .len(),
        1
    );
    let edited = repository.load_conversation(chat).unwrap().unwrap();
    drop(repository);
    let reopened = SqliteRepository::open(&file.0).unwrap();
    assert_eq!(reopened.load_conversation(chat).unwrap().unwrap(), edited);
    assert_eq!(
        reopened
            .search_conversations("Modernized", 10)
            .unwrap()
            .len(),
        1
    );
    assert_integrity(&Connection::open(&file.0).unwrap());
}
