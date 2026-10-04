use conversation_model::{ContentBlock, MessageRole, SyncPolicy};
use omarchy_owui_app_core::AppCore;
use omarchy_owui_openwebui_protocol::OpenWebUiAuth;
use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use omarchy_owui_storage::SyncQueueState;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use uuid::Uuid;

struct Database(PathBuf);
impl Drop for Database {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct Credential(CredentialId);
impl Drop for Credential {
    fn drop(&mut self) {
        let _ = KeyringSecretStore.delete(self.0);
    }
}

fn delayed_server() -> (String, JoinHandle<()>, Receiver<()>, Sender<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (ready_tx, ready_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let worker = thread::spawn(move || {
        let (mut create, _) = listener.accept().unwrap();
        let create_request = read_request(&mut create);
        let request: Value =
            serde_json::from_str(create_request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let chat = request["chat"].clone();
        write_json(&mut create, r#"{"id":"remote-race"}"#);

        let (mut readback, _) = listener.accept().unwrap();
        let _request = read_request(&mut readback);
        ready_tx.send(()).unwrap();
        release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let response = json!({"id":"remote-race","chat":chat}).to_string();
        write_json(&mut readback, &response);
    });
    (format!("http://{address}"), worker, ready_rx, release_tx)
}

fn read_request(stream: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 2048];
    let mut expected = None;
    loop {
        let count = stream.read(&mut chunk).unwrap();
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
        if expected.is_none() {
            if let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&bytes[..end]);
                let length = headers
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .find_map(|(name, value)| {
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or_default();
                expected = Some(end + 4 + length);
            }
        }
        if expected.is_some_and(|length| bytes.len() >= length) {
            break;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn write_json(stream: &mut TcpStream, body: &str) {
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(), body
    );
    stream.write_all(response.as_bytes()).unwrap();
}

#[test]
#[ignore = "requires an unlocked session Secret Service"]
fn concurrent_local_turn_is_not_overwritten_by_stale_remote_readback() {
    let (base_url, server, get_started, release) = delayed_server();
    let path = std::env::temp_dir().join(format!("omarchy-sync-race-{}.sqlite3", Uuid::new_v4()));
    let _database = Database(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let instance = app
        .save_openwebui_instance(
            "Race test",
            &base_url,
            OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
        )
        .unwrap();
    let _credential = Credential(instance.credential_id);
    let mut conversation = app.create_conversation("Race").unwrap();
    app.append_message(
        &mut conversation,
        None,
        MessageRole::User,
        vec![ContentBlock::Text("First turn".into())],
        None,
        None,
    )
    .unwrap();
    let conversation = app
        .set_conversation_sync_policy(conversation.id, SyncPolicy::Synced, Some(instance.id))
        .unwrap();
    let conversation_id = conversation.id;
    let worker = thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime
            .block_on(app.process_next_openwebui_sync(instance.id, 30_000))
            .unwrap()
            .unwrap()
    });

    get_started.recv_timeout(Duration::from_secs(5)).unwrap();
    let mut concurrent_app = AppCore::open(&path).unwrap();
    let mut latest = concurrent_app
        .load_conversation(conversation_id)
        .unwrap()
        .unwrap();
    let parent = latest.active_message_id;
    concurrent_app
        .append_message(
            &mut latest,
            parent,
            MessageRole::User,
            vec![ContentBlock::Text("Second concurrent turn".into())],
            None,
            None,
        )
        .unwrap();
    let newest_message_id = latest.messages.last().unwrap().id;
    release.send(()).unwrap();

    let processed = worker.join().unwrap();
    server.join().unwrap();
    let stored = concurrent_app
        .load_conversation(conversation_id)
        .unwrap()
        .unwrap();

    assert_eq!(stored.messages.len(), 2);
    assert_eq!(
        stored.messages[1].content_blocks,
        vec![ContentBlock::Text("Second concurrent turn".into())]
    );
    assert_eq!(stored.sync_policy, SyncPolicy::Synced);
    assert_eq!(stored.active_message_id, Some(newest_message_id));
    assert_eq!(processed.state, SyncQueueState::Pending);
}
