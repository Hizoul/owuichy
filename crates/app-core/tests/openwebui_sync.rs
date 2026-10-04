use conversation_model::{ContentBlock, MessageRole, SyncPolicy};
use omarchy_owui_app_core::AppCore;
use omarchy_owui_openwebui_protocol::OpenWebUiAuth;
use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use omarchy_owui_storage::SyncQueueState;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use uuid::Uuid;

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct CredentialCleanup(CredentialId);

impl Drop for CredentialCleanup {
    fn drop(&mut self) {
        let _ = KeyringSecretStore.delete(self.0);
    }
}

fn start_upload_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let mut requests = Vec::new();
        let mut readback = Value::Null;
        for index in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            if index == 0 {
                let request_body: Value =
                    serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
                readback = json!({"id":"remote-chat-new","chat":request_body["chat"]});
            }
            let response_body = if index == 0 {
                r#"{"id":"remote-chat-new"}"#.to_owned()
            } else {
                readback.to_string()
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_import_server() -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let request = read_request(&mut stream);
        let body = r#"{"id":"remote-chat-imported","chat":{"title":"Imported","history":{"currentId":"remote-message-1","messages":{"remote-message-1":{"id":"remote-message-1","parentId":null,"childrenIds":[],"role":"user","content":"Remote question","timestamp":1700000000}}}}}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(response.as_bytes()).unwrap();
        request
    });
    (format!("http://{address}"), worker)
}

fn start_unavailable_server() -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let request = read_request(&mut stream);
        stream
            .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .unwrap();
        request
    });
    (format!("http://{address}"), worker)
}

fn start_conflict_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let import_body = r#"{"id":"remote-chat-conflict","chat":{"title":"Conflict","history":{"currentId":"remote-message-1","messages":{"remote-message-1":{"id":"remote-message-1","parentId":null,"childrenIds":[],"role":"user","content":"Preserve me","timestamp":1700000000}}}}}"#;
        let remote_deleted_body = r#"{"id":"remote-chat-conflict","chat":{"title":"Conflict","history":{"currentId":null,"messages":{}}}}"#;
        let mut requests = Vec::new();
        for index in 0..3 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            requests.push(read_request(&mut stream));
            let (status, body) = match index {
                0 => ("200 OK", import_body),
                1 => ("200 OK", ""),
                _ => ("200 OK", remote_deleted_body),
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(), body
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn read_request(stream: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 2048];
    let mut expected_length = None;
    loop {
        let count = stream.read(&mut chunk).unwrap();
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
        if expected_length.is_none() {
            if let Some(header_end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&bytes[..header_end]);
                let length = headers
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .find_map(|(name, value)| {
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or_default();
                expected_length = Some(header_end + 4 + length);
            }
        }
        if expected_length.is_some_and(|length| bytes.len() >= length) {
            break;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn app_with_instance(base_url: &str) -> (AppCore, TemporaryDatabase, CredentialCleanup, Uuid) {
    let path =
        std::env::temp_dir().join(format!("omarchy-openwebui-sync-{}.sqlite3", Uuid::new_v4()));
    let cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let instance = app
        .save_openwebui_instance(
            "Mock Open WebUI",
            base_url,
            OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
        )
        .unwrap();
    (
        app,
        cleanup,
        CredentialCleanup(instance.credential_id),
        instance.id,
    )
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn uploads_local_chat_and_persists_mappings_after_remote_readback() {
    let (base_url, server) = start_upload_server();
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let mut conversation = app.create_conversation("Local upload").unwrap();
    app.append_message(
        &mut conversation,
        None,
        MessageRole::User,
        vec![ContentBlock::Text("Question".into())],
        None,
        None,
    )
    .unwrap();
    let local_message_id = conversation.messages[0].id;
    let conversation = app
        .set_conversation_sync_policy(conversation.id, SyncPolicy::Synced, Some(instance_id))
        .unwrap();

    let processed = app
        .process_next_openwebui_sync(instance_id, 30_000)
        .await
        .unwrap()
        .unwrap();
    let requests = server.join().unwrap();
    let stored = app.load_conversation(conversation.id).unwrap().unwrap();

    assert_eq!(processed.state, SyncQueueState::Completed);

    assert_eq!(requests.len(), 2);
    assert!(requests[0].starts_with("POST /api/v1/chats/new "));
    assert!(requests[1].starts_with("GET /api/v1/chats/remote-chat-new "));
    assert_eq!(
        stored.remote_mappings[&instance_id.to_string()],
        "remote-chat-new"
    );
    assert_eq!(stored.messages[0].id, local_message_id);
    assert_eq!(
        stored.messages[0].remote_mappings[&instance_id.to_string()],
        local_message_id.to_string()
    );
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn imports_remote_chat_and_persists_instance_scoped_mappings() {
    let (base_url, server) = start_import_server();
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);

    let imported = app
        .import_openwebui_chat(instance_id, "remote-chat-imported")
        .await
        .unwrap();
    let request = server.join().unwrap();
    let stored = app
        .load_conversation_by_remote_mapping(instance_id, "remote-chat-imported")
        .unwrap()
        .unwrap();

    assert!(request.starts_with("GET /api/v1/chats/remote-chat-imported "));
    assert_eq!(stored.id, imported.id);
    assert_eq!(
        stored.messages[0].remote_mappings[&instance_id.to_string()],
        "remote-message-1"
    );
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn transient_sync_failure_is_retried_later_without_losing_local_conversation() {
    let (base_url, server) = start_unavailable_server();
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let mut conversation = app.create_conversation("Retry later").unwrap();
    app.append_message(
        &mut conversation,
        None,
        MessageRole::User,
        vec![ContentBlock::Text(
            "Local only until service returns".into(),
        )],
        None,
        None,
    )
    .unwrap();
    let conversation_id = conversation.id;
    app.set_conversation_sync_policy(conversation_id, SyncPolicy::Synced, Some(instance_id))
        .unwrap();
    let queued = app
        .enqueue_openwebui_sync(instance_id, conversation_id)
        .unwrap();
    assert_eq!(queued.state, SyncQueueState::Pending);

    let processed = app
        .process_next_openwebui_sync(instance_id, 30_000)
        .await
        .unwrap()
        .unwrap();
    let request = server.join().unwrap();
    let stored = app.load_conversation(conversation_id).unwrap().unwrap();

    assert!(request.starts_with("POST /api/v1/chats/new "));
    assert_eq!(processed.state, SyncQueueState::Pending);
    assert_eq!(processed.attempt_count, 1);
    assert_eq!(processed.last_error.as_deref(), Some("Open WebUI HTTP 503"));
    assert!(processed.next_attempt_at_ms > queued.next_attempt_at_ms);
    assert_eq!(stored.id, conversation_id);
    assert_eq!(stored.messages.len(), 1);
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn remote_message_deletion_marks_conflict_without_deleting_local_copy() {
    let (base_url, server) = start_conflict_server();
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "remote-chat-conflict")
        .await
        .unwrap();
    let queue_item = app
        .enqueue_openwebui_sync(instance_id, imported.id)
        .unwrap();

    let processed = app
        .process_next_openwebui_sync(instance_id, 30_000)
        .await
        .unwrap()
        .unwrap();
    let requests = server.join().unwrap();
    let still_local = app.load_conversation(imported.id).unwrap().unwrap();

    assert_eq!(requests.len(), 3);
    assert!(requests[0].starts_with("GET /api/v1/chats/remote-chat-conflict "));
    assert!(requests[1].starts_with("POST /api/v1/chats/remote-chat-conflict "));
    assert!(requests[2].starts_with("GET /api/v1/chats/remote-chat-conflict "));
    assert_eq!(processed.id, queue_item.id);
    assert_eq!(processed.state, SyncQueueState::Conflict);
    assert_eq!(
        processed.last_error.as_deref(),
        Some("Remote conversation changed")
    );
    assert_eq!(still_local.messages.len(), 1);
    assert_eq!(
        still_local.messages[0].content_blocks,
        imported.messages[0].content_blocks
    );
    let recovery_item = app
        .upload_conflict_as_new_remote(instance_id, imported.id)
        .unwrap();
    let recovered_local = app.load_conversation(imported.id).unwrap().unwrap();
    assert_eq!(recovery_item.state, SyncQueueState::Pending);
    assert!(recovery_item.generation > processed.generation);
    assert!(recovered_local.remote_mappings.is_empty());
    assert!(recovered_local
        .messages
        .iter()
        .all(|message| message.remote_mappings.is_empty()));
    assert_eq!(recovered_local.messages.len(), 1);
}
