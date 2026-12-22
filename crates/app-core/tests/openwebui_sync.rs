use conversation_model::{
    ContentBlock, Conversation, GenerationRoute, GenerationState, MessageRole,
};
use owuichy_app_core::{AppCore, AppCoreError};
use owuichy_openwebui_protocol::{OpenWebUiAuth, OpenWebUiError};
use owuichy_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use owuichy_storage::{SqliteRepository, SyncQueueState};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const REMOTE_CREATE_DB_ENV: &str = "OWUICHY_REMOTE_CREATE_DB";
const REMOTE_CREATE_INSTANCE_ENV: &str = "OWUICHY_REMOTE_CREATE_INSTANCE";

#[tokio::test]
async fn remote_create_worker_child_waits_for_create_response() {
    let (Ok(database_path), Ok(instance_id)) = (
        std::env::var(REMOTE_CREATE_DB_ENV),
        std::env::var(REMOTE_CREATE_INSTANCE_ENV),
    ) else {
        return;
    };
    let instance_id = Uuid::parse_str(&instance_id).unwrap();
    let mut app = AppCore::open(database_path).unwrap();
    let result = app
        .process_next_openwebui_sync(instance_id, 1)
        .await
        .unwrap();
    assert!(
        result.is_some(),
        "child should send the queued create request"
    );
}

struct SyncWorkerChild(Child);

impl Drop for SyncWorkerChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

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

fn start_import_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let bodies = [
            r#"{"id":"remote-chat-imported","chat":{"title":"Imported","history":{"currentId":"remote-message-1","messages":{"remote-message-1":{"id":"remote-message-1","parentId":null,"childrenIds":[],"role":"user","content":"Remote question","timestamp":1700000000}}}}}"#,
            r#"{"id":"remote-chat-imported","chat":{"title":"Imported","history":{"currentId":"remote-message-1","messages":{"remote-message-1":{"id":"remote-message-1","parentId":null,"childrenIds":[],"role":"user","content":"Remote question refreshed","timestamp":1700000000}}}}}"#,
        ];
        let mut requests = Vec::new();
        for body in bodies {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            requests.push(read_request(&mut stream));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(), body
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_discovery_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let responses = [
            ("GET /api/v1/chats/", r#"[{"id":"remote-chat-discovered"}]"#),
            (
                "GET /api/v1/chats/remote-chat-discovered",
                r#"{"id":"remote-chat-discovered","chat":{"title":"Discovered remotely","history":{"currentId":"remote-message","messages":{"remote-message":{"id":"remote-message","parentId":null,"childrenIds":[],"role":"user","content":"From another client","timestamp":1700000000}}}}}"#,
            ),
        ];
        let mut requests = Vec::new();
        for (expected, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            assert!(request.starts_with(expected));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(), body
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_remote_deletion_server(detail_status: u16) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let responses = [
            (
                200,
                "OK",
                r#"{"id":"remote-chat-deleted","chat":{"title":"Remote title","history":{"currentId":"remote-user-1","messages":{"remote-user-1":{"id":"remote-user-1","parentId":null,"childrenIds":[],"role":"user","content":"Imported user","timestamp":1700000000}}}}}"#,
            ),
            (200, "OK", "[]"),
            (
                detail_status,
                if detail_status == 404 {
                    "Not Found"
                } else {
                    "Unauthorized"
                },
                "",
            ),
        ];
        let mut requests = Vec::new();
        for (index, (status, reason, body)) in responses.into_iter().enumerate() {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            let expected = match index {
                0 | 2 => "GET /api/v1/chats/remote-chat-deleted ",
                _ => "GET /api/v1/chats/?page=1&",
            };
            assert!(
                request.starts_with(expected),
                "unexpected request: {request}"
            );
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_remote_reappearance_server() -> (String, JoinHandle<Vec<String>>) {
    const CHAT: &str = r#"{"id":"remote-chat-deleted","chat":{"title":"Remote title","history":{"currentId":"remote-user-1","messages":{"remote-user-1":{"id":"remote-user-1","parentId":null,"childrenIds":[],"role":"user","content":"Imported user","timestamp":1700000000}}}}}"#;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let responses = [
            ("GET /api/v1/chats/remote-chat-deleted ", 200, "OK", CHAT),
            ("GET /api/v1/chats/?page=1&", 200, "OK", "[]"),
            (
                "GET /api/v1/chats/remote-chat-deleted ",
                404,
                "Not Found",
                "",
            ),
            (
                "GET /api/v1/chats/?page=1&",
                200,
                "OK",
                r#"[{"id":"remote-chat-deleted"}]"#,
            ),
            ("GET /api/v1/chats/remote-chat-deleted ", 200, "OK", CHAT),
        ];
        let mut requests = Vec::new();
        for (expected, status, reason, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            assert!(
                request.starts_with(expected),
                "unexpected request: {request}"
            );
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_reappearance_read_failure_server() -> (String, JoinHandle<Vec<String>>) {
    const CHAT: &str = r#"{"id":"remote-chat-deleted","chat":{"title":"Remote title","history":{"currentId":"remote-user-1","messages":{"remote-user-1":{"id":"remote-user-1","parentId":null,"childrenIds":[],"role":"user","content":"Imported user","timestamp":1700000000}}}}}"#;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let responses = [
            ("GET /api/v1/chats/remote-chat-deleted ", 200, "OK", CHAT),
            (
                "GET /api/v1/chats/?page=1&",
                200,
                "OK",
                r#"[{"id":"remote-chat-deleted"}]"#,
            ),
            (
                "GET /api/v1/chats/remote-chat-deleted ",
                503,
                "Service Unavailable",
                "",
            ),
        ];
        let mut requests = Vec::new();
        for (expected, status, reason, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            assert!(request.starts_with(expected));
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_mapped_reconciliation_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let responses = [
            (
                "GET /api/v1/chats/remote-chat-reconcile",
                r#"{"id":"remote-chat-reconcile","chat":{"title":"Before remote edit","history":{"currentId":"remote-user","messages":{"remote-user":{"id":"remote-user","parentId":null,"childrenIds":[],"role":"user","content":"Original prompt","timestamp":1700000000}}}}}"#,
            ),
            ("GET /api/v1/chats/", r#"[{"id":"remote-chat-reconcile"}]"#),
            (
                "GET /api/v1/chats/remote-chat-reconcile",
                r#"{"id":"remote-chat-reconcile","chat":{"title":"Remote title","history":{"currentId":"remote-assistant","messages":{"remote-user":{"id":"remote-user","parentId":null,"childrenIds":["remote-assistant"],"role":"user","content":"Original prompt","timestamp":1700000000},"remote-assistant":{"id":"remote-assistant","parentId":"remote-user","childrenIds":[],"role":"assistant","content":"Remote continuation","timestamp":1700000001}}}}}"#,
            ),
        ];
        let mut requests = Vec::new();
        for (expected, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            assert!(request.starts_with(expected));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(), body
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_mapped_conflict_reconciliation_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let initial = r#"{"id":"remote-chat-reconcile","chat":{"title":"Before remote edit","history":{"currentId":"remote-user","messages":{"remote-user":{"id":"remote-user","parentId":null,"childrenIds":[],"role":"user","content":"Original prompt","timestamp":1700000000}}}}}"#;
        let changed = r#"{"id":"remote-chat-reconcile","chat":{"title":"Remote title","history":{"currentId":"remote-assistant","messages":{"remote-user":{"id":"remote-user","parentId":null,"childrenIds":["remote-assistant"],"role":"user","content":"Original prompt","timestamp":1700000000},"remote-assistant":{"id":"remote-assistant","parentId":"remote-user","childrenIds":[],"role":"assistant","content":"Remote continuation","timestamp":1700000001}}}}}"#;
        let responses = [
            ("GET /api/v1/chats/remote-chat-reconcile", initial),
            ("GET /api/v1/chats/", r#"[{"id":"remote-chat-reconcile"}]"#),
            ("GET /api/v1/chats/remote-chat-reconcile", changed),
            ("GET /api/v1/chats/remote-chat-reconcile", changed),
            // Conflict adoption: existence check, then the import.
            ("GET /api/v1/chats/remote-chat-reconcile", changed),
            ("GET /api/v1/chats/remote-chat-reconcile", changed),
        ];
        let mut requests = Vec::new();
        for (expected, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            assert!(request.starts_with(expected));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(), body
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_task_reconciliation_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let initial = r#"{"id":"remote-chat-reconcile","chat":{"title":"Task recovery","history":{"currentId":"remote-user","messages":{"remote-user":{"id":"remote-user","parentId":null,"childrenIds":[],"role":"user","content":"Original prompt","timestamp":1700000000}}}}}"#;
        let responses = [
            ("GET /api/v1/chats/remote-chat-reconcile", initial),
            (
                "GET /api/v1/chats/remote-chat-reconcile/runs",
                r#"{"task_ids":["remote-task-1"]}"#,
            ),
            (
                "GET /api/v1/chats/remote-chat-reconcile/runs",
                r#"{"task_ids":["remote-task-1"]}"#,
            ),
        ];
        let mut requests = Vec::new();
        for (expected, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            assert!(request.starts_with(expected));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(), body
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_completed_task_reconciliation_server(
    include_chat_listing: bool,
) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let initial = r#"{"id":"remote-chat-reconcile","chat":{"title":"Task recovery","history":{"currentId":"remote-user","messages":{"remote-user":{"id":"remote-user","parentId":null,"childrenIds":[],"role":"user","content":"Original prompt","timestamp":1700000000}}}}}"#;
        let completed = r#"{"id":"remote-chat-reconcile","chat":{"title":"Task recovery","history":{"currentId":"remote-assistant","messages":{"remote-user":{"id":"remote-user","parentId":null,"childrenIds":["remote-assistant"],"role":"user","content":"Original prompt","timestamp":1700000000},"remote-assistant":{"id":"remote-assistant","parentId":"remote-user","childrenIds":[],"role":"assistant","content":"Remote answer completed after restart","timestamp":1700000001,"done":true}}}}}"#;
        let mut responses = vec![("GET /api/v1/chats/remote-chat-reconcile", initial)];
        if include_chat_listing {
            responses.push(("GET /api/v1/chats/", r#"[{"id":"remote-chat-reconcile"}]"#));
        }
        responses.extend([
            (
                "GET /api/v1/chats/remote-chat-reconcile/runs",
                r#"{"task_ids":[]}"#,
            ),
            // Task reconciliation reads the chat record to tell a paused run from
            // a finished one, then the chat import fetches it again.
            ("GET /api/v1/chats/remote-chat-reconcile", completed),
            ("GET /api/v1/chats/remote-chat-reconcile", completed),
        ]);
        let mut requests = Vec::new();
        for (expected, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            assert!(request.starts_with(expected));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(), body
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_paused_ask_user_reconciliation_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let initial = json!({
            "id": "remote-chat-reconcile",
            "chat": {
                "title": "Paused ask_user",
                "history": {
                    "currentId": "remote-user",
                    "messages": {
                        "remote-user": {
                            "id": "remote-user",
                            "parentId": null,
                            "childrenIds": ["remote-assistant"],
                            "role": "user",
                            "content": "Original prompt",
                            "timestamp": 1_700_000_000
                        }
                    }
                }
            }
        });
        // Sanitized copy of the 0.14.3 chat record while its built-in ask_user
        // tool waits for the browser answer.
        let paused = json!({
            "id": "remote-chat-reconcile",
            "chat": {
                "title": "Paused ask_user",
                "history": {
                    "currentId": "remote-assistant",
                    "messages": {
                        "remote-user": {
                            "id": "remote-user",
                            "parentId": null,
                            "childrenIds": ["remote-assistant"],
                            "role": "user",
                            "content": "Original prompt",
                            "timestamp": 1_700_000_000
                        },
                        "remote-assistant": {
                            "id": "remote-assistant",
                            "parentId": "remote-user",
                            "childrenIds": [],
                            "role": "assistant",
                            "content": "",
                            "model": "test/ask-user",
                            "done": false,
                            "timestamp": 1_700_000_001,
                            "meta": {"run_id": "run-1"},
                            "output": [{
                                "type": "function_call",
                                "id": "call_test_1",
                                "call_id": "call_test_1",
                                "name": "ask_user",
                                "arguments": "{\"questions\":[{\"id\":\"q1\",\"header\":\"Test question\",\"question\":\"Which option?\",\"options\":[{\"label\":\"First\",\"description\":\"Recommended\"},{\"label\":\"Second\",\"description\":\"Alternative\"}],\"allow_other\":true}],\"allow_other\":true,\"timeout_ms\":120000}",
                                "status": "pending",
                                "tool_id": "builtin:ask_user",
                                "tool_type": "builtin"
                            }]
                        }
                    }
                }
            }
        });
        let empty_runs = json!({"run_ids": []});
        let responses = [
            (
                "GET /api/v1/chats/remote-chat-reconcile",
                initial.to_string(),
            ),
            (
                "GET /api/v1/chats/remote-chat-reconcile/runs",
                empty_runs.to_string(),
            ),
            (
                "GET /api/v1/chats/remote-chat-reconcile",
                paused.to_string(),
            ),
            (
                "GET /api/v1/chats/remote-chat-reconcile/runs",
                empty_runs.to_string(),
            ),
            (
                "GET /api/v1/chats/remote-chat-reconcile",
                paused.to_string(),
            ),
        ];
        let mut requests = Vec::new();
        for (expected, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            assert!(
                request.starts_with(expected),
                "unexpected request: {}",
                request.lines().next().unwrap_or_default()
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_missing_exact_chat_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let initial = r#"{"id":"remote-chat-missing","chat":{"title":"Task recovery","history":{"currentId":"remote-user","messages":{"remote-user":{"id":"remote-user","parentId":null,"childrenIds":[],"role":"user","content":"Original prompt","timestamp":1700000000}}}}}"#;
        let responses = [
            (
                "GET /api/v1/chats/remote-chat-missing",
                200,
                initial.to_owned(),
            ),
            (
                "GET /api/v1/chats/remote-chat-missing/runs",
                200,
                r#"{"task_ids":[]}"#.to_owned(),
            ),
            // Task reconciliation reads the chat record to tell a paused run from
            // a finished one, then the caller fetches it again and sees the 404.
            ("GET /api/v1/chats/remote-chat-missing", 404, String::new()),
            ("GET /api/v1/chats/remote-chat-missing", 404, String::new()),
        ];
        let mut requests = Vec::new();
        for (expected, status, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            assert!(request.starts_with(expected));
            let reason = if status == 404 { "Not Found" } else { "OK" };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(), body
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_delayed_task_lookup_server(
    request_seen: tokio::sync::oneshot::Sender<()>,
    resume: std::sync::mpsc::Receiver<()>,
) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let initial = r#"{"id":"remote-chat-reconcile","chat":{"title":"Task recovery","history":{"currentId":"remote-user","messages":{"remote-user":{"id":"remote-user","parentId":null,"childrenIds":[],"role":"user","content":"Original prompt","timestamp":1700000000}}}}}"#;
        let (mut stream, _) = listener.accept().unwrap();
        let initial_request = read_request(&mut stream);
        assert!(initial_request.starts_with("GET /api/v1/chats/remote-chat-reconcile "));
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            initial.len(), initial
        );
        stream.write_all(response.as_bytes()).unwrap();

        let (mut stream, _) = listener.accept().unwrap();
        let task_request = read_request(&mut stream);
        assert!(task_request.starts_with("GET /api/v1/chats/remote-chat-reconcile/runs "));
        request_seen.send(()).unwrap();
        resume.recv().unwrap();
        let body = r#"{"task_ids":[]}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(), body
        );
        stream.write_all(response.as_bytes()).unwrap();
        vec![initial_request, task_request]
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
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let import_body = r#"{"id":"remote-chat-conflict","chat":{"title":"Conflict","history":{"currentId":"remote-message-1","messages":{"remote-message-1":{"id":"remote-message-1","parentId":null,"childrenIds":[],"role":"user","content":"Preserve me","timestamp":1700000000}}}}}"#;
        let changed_body = r#"{"id":"remote-chat-conflict","chat":{"title":"Remote rename","history":{"currentId":"remote-message-2","messages":{"remote-message-1":{"id":"remote-message-1","parentId":null,"childrenIds":["remote-message-2","remote-message-3"],"role":"user","content":"Externally edited base","timestamp":1700000000},"remote-message-2":{"id":"remote-message-2","parentId":"remote-message-1","childrenIds":[],"role":"assistant","content":"External continuation","timestamp":1700000001},"remote-message-3":{"id":"remote-message-3","parentId":"remote-message-1","childrenIds":[],"role":"assistant","content":"Alternative branch","timestamp":1700000002}}}}}"#;
        let mut requests = Vec::new();
        for body in [import_body, changed_body] {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            let (mut stream, _) = loop {
                match listener.accept() {
                    Ok(connection) => break connection,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        if std::time::Instant::now() >= deadline {
                            return requests;
                        }
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("mock listener failed: {error}"),
                }
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            requests.push(read_request(&mut stream));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(), body
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_existing_update_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let body = r#"{"id":"remote-chat-existing","chat":{"title":"Existing","history":{"currentId":"remote-message-1","messages":{"remote-message-1":{"id":"remote-message-1","parentId":null,"childrenIds":[],"role":"user","content":"Keep this","timestamp":1700000000}}}}}"#;
        let mut requests = Vec::new();
        let mut updated_chat = Value::Null;
        for index in 0..4 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            if index == 2 {
                let request_body: Value =
                    serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
                updated_chat = request_body["chat"].clone();
            }
            let response_body = match index {
                0 | 1 => body.to_owned(),
                2 => String::new(),
                _ => json!({"id":"remote-chat-existing","chat":updated_chat}).to_string(),
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(), response_body
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_generated_title_server(
    remote_content: &str,
    request_count: usize,
) -> (String, JoinHandle<(Vec<String>, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let remote_content = remote_content.to_owned();
    let worker = thread::spawn(move || {
        let original = json!({
            "id": "remote-chat-title",
            "chat": {
                "title": "New conversation",
                "history": {
                    "currentId": "remote-user",
                    "messages": {
                        "remote-user": {
                            "id": "remote-user",
                            "parentId": null,
                            "childrenIds": [],
                            "role": "user",
                            "content": "Original prompt",
                            "timestamp": 1700000000
                        }
                    }
                }
            }
        });
        let generated = json!({
            "id": "remote-chat-title",
            "chat": {
                "title": "Generated by Open WebUI",
                "history": {
                    "currentId": "remote-user",
                    "messages": {
                        "remote-user": {
                            "id": "remote-user",
                            "parentId": null,
                            "childrenIds": [],
                            "role": "user",
                            "content": remote_content,
                            "timestamp": 1700000000
                        }
                    }
                }
            }
        });
        let mut requests = Vec::new();
        let mut remote = original.clone();
        for index in 0..request_count {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            let (phase, status, response_body) = if request.starts_with("POST ") {
                assert!(request.starts_with("POST /api/v1/chats/remote-chat-title "));
                let request_body: Value =
                    serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
                remote["chat"] = request_body["chat"].clone();
                ("rename update", 200, String::new())
            } else {
                assert!(request.starts_with("GET /api/v1/chats/remote-chat-title "));
                let phase = match index {
                    0 => "import baseline",
                    1 => {
                        remote = generated.clone();
                        "title refresh"
                    }
                    2 => "sync preflight",
                    _ => "sync readback",
                };
                (phase, 200, remote.to_string())
            };
            let response = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(), response_body
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(format!("{phase}: {request}"));
        }
        (requests, remote)
    });
    (format!("http://{address}"), worker)
}

fn start_one_shot_import_server() -> (String, SocketAddr, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let request = read_request(&mut stream);
        let body = r#"{"id":"remote-chat-existing","chat":{"title":"Existing","history":{"currentId":"remote-message-1","messages":{"remote-message-1":{"id":"remote-message-1","parentId":null,"childrenIds":[],"role":"user","content":"Keep this","timestamp":1700000000}}}}}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(), body
        );
        stream.write_all(response.as_bytes()).unwrap();
        request
    });
    (format!("http://{address}"), address, worker)
}

fn start_reconnected_update_server(address: SocketAddr) -> JoinHandle<Vec<String>> {
    let listener = TcpListener::bind(address).unwrap();
    thread::spawn(move || {
        let base = json!({
            "id": "remote-chat-existing",
            "chat": {
                "title": "Existing",
                "history": {
                    "currentId": "remote-message-1",
                    "messages": {
                        "remote-message-1": {
                            "id": "remote-message-1",
                            "parentId": null,
                            "childrenIds": [],
                            "role": "user",
                            "content": "Keep this",
                            "timestamp": 1700000000
                        }
                    }
                }
            }
        });
        let mut requests = Vec::new();
        let mut updated_chat = Value::Null;
        for index in 0..3 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            if index == 1 {
                let payload: Value =
                    serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
                updated_chat = payload["chat"].clone();
            }
            let response_body = match index {
                0 => base.to_string(),
                1 => String::new(),
                _ => json!({"id":"remote-chat-existing","chat":updated_chat}).to_string(),
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(), response_body
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    })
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

fn metadata_chat() -> Value {
    json!({
        "id": "metadata-chat",
        "meta": {"tags": ["keep-tag"], "custom": {"opaque": true}},
        "pinned": true,
        "folder_id": "keep-folder",
        "archived": true,
        "share_id": "keep-share",
        "chat": {
            "title": "Metadata fixture",
            "models": ["remote-model", "another-model"],
            "params": {"temperature": 0.4},
            "files": [{"id": "remote-file", "name": "reference.txt"}],
            "vendor_chat": {"retain": [1, 2]},
            "history": {
                "currentId": "answer",
                "vendor_history": {"keep": true},
                "messages": {
                    "question": {
                        "id": "question", "parentId": null,
                        "childrenIds": ["answer", "alternative"], "role": "user",
                        "content": "Preserve the whole tree", "timestamp": 1700000000,
                        "files": [{"id": "message-file"}]
                    },
                    "answer": {
                        "id": "answer", "parentId": "question", "childrenIds": [],
                        "role": "assistant", "content": "Active answer", "timestamp": 1700000001,
                        "model": "remote-model", "modelName": "Remote display name", "modelIdx": 1,
                        "done": true, "annotation": {"rating": 1}, "usage": {"tokens": 12},
                        "sources": [{"title": "Reference", "url": "https://example.test/ref", "snippet": "Evidence", "extra": {"keep": true}}]
                    },
                    "alternative": {
                        "id": "alternative", "parentId": "question", "childrenIds": [],
                        "role": "assistant", "content": "Inactive answer", "timestamp": 1700000002,
                        "model": "another-model", "done": true, "vendor_message": {"keep": true}
                    }
                }
            }
        }
    })
}

fn start_metadata_server(tamper: Option<fn(&mut Value)>) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let base = metadata_chat();
        let mut readback = base.clone();
        let mut requests = Vec::new();
        for index in 0..4 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            if index == 2 {
                let payload: Value =
                    serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
                readback["chat"] = payload["chat"].clone();
                if let Some(tamper) = tamper {
                    tamper(&mut readback);
                }
            }
            let body = match index {
                0 | 1 => base.to_string(),
                2 => String::new(),
                _ => readback.to_string(),
            };
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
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
async fn discovers_and_imports_new_remote_chats() {
    let (base_url, server) = start_discovery_server();
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);

    let discovered = app.reconcile_openwebui_chats(instance_id).await.unwrap();
    let requests = server.join().unwrap();

    assert_eq!(discovered.len(), 1);
    assert_eq!(discovered[0].title, "Discovered remotely");
    assert_eq!(
        discovered[0].remote_mappings[&instance_id.to_string()],
        "remote-chat-discovered"
    );
    assert_eq!(discovered[0].messages.len(), 1);
    assert_eq!(
        discovered[0].messages[0].content_blocks,
        vec![ContentBlock::Text("From another client".into())]
    );
    assert!(requests[0].starts_with("GET /api/v1/chats/?page=1&"));
    assert!(requests[1].starts_with("GET /api/v1/chats/remote-chat-discovered "));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn pulls_remote_updates_for_clean_mapped_chats() {
    let (base_url, server) = start_mapped_reconciliation_server();
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let original = app
        .import_openwebui_chat(instance_id, "remote-chat-reconcile")
        .await
        .unwrap();

    let reconciled = app.reconcile_openwebui_chats(instance_id).await.unwrap();
    let requests = server.join().unwrap();

    assert_eq!(reconciled.len(), 1);
    assert_eq!(reconciled[0].id, original.id);
    assert_eq!(reconciled[0].title, "Remote title");
    assert_eq!(reconciled[0].messages.len(), 2);
    assert_eq!(
        reconciled[0].messages[1].content_blocks,
        vec![ContentBlock::Text("Remote continuation".into())]
    );
    assert!(requests[0].starts_with("GET /api/v1/chats/remote-chat-reconcile "));
    assert!(requests[1].starts_with("GET /api/v1/chats/?page=1&"));
    assert!(requests[2].starts_with("GET /api/v1/chats/remote-chat-reconcile "));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn remote_update_conflicts_with_local_edit_without_overwriting_it() {
    let (base_url, server) = start_mapped_conflict_reconciliation_server();
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let conversation = app
        .import_openwebui_chat(instance_id, "remote-chat-reconcile")
        .await
        .unwrap();
    app.rename_conversation(conversation.id, "Local rename")
        .unwrap();

    let reconciled = app.reconcile_openwebui_chats(instance_id).await.unwrap();
    assert_eq!(reconciled.len(), 1);
    assert_eq!(reconciled[0].title, "Local rename");
    let status = app
        .process_next_openwebui_sync(instance_id, 120_000)
        .await
        .unwrap()
        .unwrap();
    let requests = server.join().unwrap();

    // The server is the source of truth: the conflict is resolved by taking its copy.
    assert_eq!(status.state, SyncQueueState::Completed);
    let local = app.load_conversation(conversation.id).unwrap().unwrap();
    assert_eq!(local.title, "Remote title");
    assert!(requests[3].starts_with("GET /api/v1/chats/remote-chat-reconcile "));
    assert!(requests.iter().all(|request| !request.starts_with("POST ")));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn generated_title_refresh_advances_sync_base_when_only_title_changed() {
    let (base_url, server) = start_generated_title_server("Original prompt", 2);
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "remote-chat-title")
        .await
        .unwrap();
    assert_eq!(imported.title, "New conversation");
    app.attach_conversation_to_instance(imported.id, instance_id)
        .unwrap();

    let repository = SqliteRepository::open(&database_cleanup.0).unwrap();
    let (base_before_refresh, _) = repository
        .load_sync_base(&instance_id.to_string(), imported.id)
        .unwrap()
        .unwrap();
    let base_before_refresh: Value = serde_json::from_str(&base_before_refresh).unwrap();
    assert_eq!(base_before_refresh["chat"]["title"], "New conversation");

    assert_eq!(
        app.refresh_openwebui_conversation_title(instance_id, imported.id)
            .await
            .unwrap()
            .as_deref(),
        Some("Generated by Open WebUI")
    );
    let refreshed = app.load_conversation(imported.id).unwrap().unwrap();
    assert_eq!(refreshed.title, "Generated by Open WebUI");
    let (base_after_refresh, _) = repository
        .load_sync_base(&instance_id.to_string(), imported.id)
        .unwrap()
        .unwrap();
    let base_after_refresh: Value = serde_json::from_str(&base_after_refresh).unwrap();
    let mut expected_base = base_before_refresh;
    expected_base["chat"]["title"] = json!("Generated by Open WebUI");
    let (requests, remote) = server.join().unwrap();

    assert_eq!(base_after_refresh, expected_base);
    assert_eq!(remote["chat"]["title"], "Generated by Open WebUI");
    assert_eq!(requests.len(), 2);
    assert!(requests.iter().all(|request| {
        request.contains("GET /api/v1/chats/remote-chat-title ") && !request.starts_with("POST ")
    }));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn local_rename_after_generated_title_refresh_completes_sync() {
    let (base_url, server) = start_generated_title_server("Original prompt", 5);
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "remote-chat-title")
        .await
        .unwrap();
    app.attach_conversation_to_instance(imported.id, instance_id)
        .unwrap();
    assert_eq!(
        app.refresh_openwebui_conversation_title(instance_id, imported.id)
            .await
            .unwrap()
            .as_deref(),
        Some("Generated by Open WebUI")
    );

    app.rename_conversation(imported.id, "Local rename after generated title")
        .unwrap();
    let queue = app
        .process_next_openwebui_sync(instance_id, 30_000)
        .await
        .unwrap()
        .unwrap();
    let local = app.load_conversation(imported.id).unwrap().unwrap();
    let (requests, remote) = server.join().unwrap();
    let repository = SqliteRepository::open(&database_cleanup.0).unwrap();
    let (base_json, _) = repository
        .load_sync_base(&instance_id.to_string(), imported.id)
        .unwrap()
        .unwrap();
    let base: Value = serde_json::from_str(&base_json).unwrap();

    assert_eq!(queue.state, SyncQueueState::Completed);
    assert_eq!(local.title, "Local rename after generated title");
    assert_eq!(
        remote["chat"]["title"],
        "Local rename after generated title"
    );
    assert_eq!(base, remote);
    assert_eq!(requests.len(), 5);
    assert!(requests[2].starts_with("sync preflight: GET /api/v1/chats/remote-chat-title "));
    assert!(requests[3].starts_with("rename update: POST /api/v1/chats/remote-chat-title "));
    assert!(requests[4].starts_with("sync readback: GET /api/v1/chats/remote-chat-title "));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn generated_title_refresh_preserves_sync_base_when_remote_content_also_changed() {
    let (base_url, server) = start_generated_title_server("Remote content edit", 3);
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "remote-chat-title")
        .await
        .unwrap();
    app.attach_conversation_to_instance(imported.id, instance_id)
        .unwrap();

    let repository = SqliteRepository::open(&database_cleanup.0).unwrap();
    let (base_before_refresh, _) = repository
        .load_sync_base(&instance_id.to_string(), imported.id)
        .unwrap()
        .unwrap();
    let base_before_refresh: Value = serde_json::from_str(&base_before_refresh).unwrap();
    assert_eq!(
        app.refresh_openwebui_conversation_title(instance_id, imported.id)
            .await
            .unwrap()
            .as_deref(),
        Some("Generated by Open WebUI")
    );
    app.rename_conversation(imported.id, "Local rename after remote edit")
        .unwrap();
    let queue = app
        .process_next_openwebui_sync(instance_id, 30_000)
        .await
        .unwrap()
        .unwrap();
    let (base_after_refresh, _) = repository
        .load_sync_base(&instance_id.to_string(), imported.id)
        .unwrap()
        .unwrap();
    let base_after_refresh: Value = serde_json::from_str(&base_after_refresh).unwrap();
    let (requests, remote) = server.join().unwrap();

    assert_eq!(base_after_refresh, base_before_refresh);
    assert_eq!(
        remote["chat"]["history"]["messages"]["remote-user"]["content"],
        "Remote content edit"
    );
    assert_eq!(queue.state, SyncQueueState::Conflict);
    assert_eq!(
        queue.last_error.as_deref(),
        Some("Remote chat changed or has no saved base; re-import or review before retrying")
    );
    assert_eq!(requests.len(), 3);
    assert!(requests[2].starts_with("sync preflight: GET /api/v1/chats/remote-chat-title "));
    assert!(requests.iter().all(|request| !request.contains("POST ")));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn remote_deletion_removes_local_copy_even_with_local_edits() {
    let (base_url, server) = start_remote_deletion_server(404);
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "remote-chat-deleted")
        .await
        .unwrap();
    app.attach_conversation_to_instance(imported.id, instance_id)
        .unwrap();
    app.rename_conversation(imported.id, "Local edit").unwrap();

    app.reconcile_openwebui_chats(instance_id).await.unwrap();
    assert!(app.load_conversation(imported.id).unwrap().is_none());
    assert!(app
        .incoming_remote_deletion(instance_id, imported.id)
        .unwrap()
        .is_none());
    let requests = server.join().unwrap();
    assert!(requests.iter().all(|request| !request.starts_with("POST ")));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn complete_listing_with_detail_401_confirms_remote_deletion() {
    let (base_url, server) = start_remote_deletion_server(401);
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "remote-chat-deleted")
        .await
        .unwrap();
    app.attach_conversation_to_instance(imported.id, instance_id)
        .unwrap();

    // Open WebUI 0.14 answers a deleted chat with 401 "not found"; with the chat
    // absent from the complete listing that is a confirmed remote deletion, so the
    // local copy is removed and discovery itself succeeds.
    app.reconcile_openwebui_chats(instance_id).await.unwrap();
    let requests = server.join().unwrap();

    assert!(app.load_conversation(imported.id).unwrap().is_none());
    assert_eq!(requests.len(), 3);
    assert!(requests[0].starts_with("GET /api/v1/chats/remote-chat-deleted "));
    assert!(requests[1].starts_with("GET /api/v1/chats/?page=1&"));
    assert!(requests[2].starts_with("GET /api/v1/chats/remote-chat-deleted "));
    assert!(requests.iter().all(|request| !request.starts_with("POST ")));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn claimed_upload_is_blocked_if_remote_deletion_is_recorded_before_write() {
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance("http://127.0.0.1:1");
    let conversation = app.create_conversation("Claimed upload").unwrap();
    app.attach_conversation_to_instance(conversation.id, instance_id)
        .unwrap();
    let queued = app
        .openwebui_sync_status(instance_id, conversation.id)
        .unwrap()
        .unwrap();
    let mut repository = SqliteRepository::open(&database_cleanup.0).unwrap();
    let claimed = repository
        .claim_next_sync(&instance_id.to_string(), queued.next_attempt_at_ms, 120_000)
        .unwrap()
        .unwrap();
    assert_eq!(claimed.state, SyncQueueState::Processing);
    repository
        .record_incoming_remote_deletion(
            &instance_id.to_string(),
            conversation.id,
            "remote-chat-claimed",
            queued.next_attempt_at_ms,
        )
        .unwrap();

    let upload_error = app
        .sync_openwebui_conversation(instance_id, conversation.id)
        .await
        .unwrap_err();
    assert_eq!(
        upload_error.to_string(),
        "this conversation has a confirmed remote deletion; upload is blocked"
    );
    assert_eq!(
        app.openwebui_sync_status(instance_id, conversation.id)
            .unwrap()
            .unwrap()
            .state,
        SyncQueueState::Conflict
    );
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn remote_deletion_removal_survives_restart() {
    let (base_url, server) = start_remote_deletion_server(404);
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "remote-chat-deleted")
        .await
        .unwrap();
    app.attach_conversation_to_instance(imported.id, instance_id)
        .unwrap();
    app.rename_conversation(imported.id, "Local edit").unwrap();
    app.reconcile_openwebui_chats(instance_id).await.unwrap();
    server.join().unwrap();

    let database_path = database_cleanup.0.clone();
    drop(app);
    let restarted = AppCore::open(database_path).unwrap();
    assert!(restarted.load_conversation(imported.id).unwrap().is_none());
    assert!(restarted
        .incoming_remote_deletion(instance_id, imported.id)
        .unwrap()
        .is_none());
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn reappearing_remote_chat_is_imported_again_after_local_removal() {
    let (base_url, server) = start_remote_reappearance_server();
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "remote-chat-deleted")
        .await
        .unwrap();
    app.attach_conversation_to_instance(imported.id, instance_id)
        .unwrap();

    app.reconcile_openwebui_chats(instance_id).await.unwrap();
    assert!(app.load_conversation(imported.id).unwrap().is_none());

    app.reconcile_openwebui_chats(instance_id).await.unwrap();
    server.join().unwrap();
    let reimported = app
        .load_conversation_by_remote_mapping(instance_id, "remote-chat-deleted")
        .unwrap();
    assert!(
        reimported.is_some(),
        "a reappearing chat should be imported again"
    );
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn reappearance_read_failure_preserves_confirmed_deletion() {
    let (base_url, server) = start_reappearance_read_failure_server();
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "remote-chat-deleted")
        .await
        .unwrap();
    app.attach_conversation_to_instance(imported.id, instance_id)
        .unwrap();
    let mut repository = SqliteRepository::open(&database_cleanup.0).unwrap();
    repository
        .record_incoming_remote_deletion(
            &instance_id.to_string(),
            imported.id,
            "remote-chat-deleted",
            10,
        )
        .unwrap();

    assert!(app.reconcile_openwebui_chats(instance_id).await.is_err());
    assert!(app
        .incoming_remote_deletion(instance_id, imported.id)
        .unwrap()
        .is_some());
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 3);
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn deletion_recorded_during_readback_prevents_local_sync_commit() {
    const CHAT: &str = r#"{"id":"remote-chat-deleted","chat":{"title":"Remote title","history":{"currentId":"remote-user-1","messages":{"remote-user-1":{"id":"remote-user-1","parentId":null,"childrenIds":[],"role":"user","content":"Imported user","timestamp":1700000000}}}}}"#;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (update_started_tx, update_started_rx) = mpsc::channel();
    let (continue_update_tx, continue_update_rx) = mpsc::channel();
    let server = thread::spawn(move || {
        let mut requests = Vec::new();
        for index in 0..4 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            match index {
                0 | 1 => assert!(request.starts_with("GET /api/v1/chats/remote-chat-deleted ")),
                2 => assert!(request.starts_with("POST /api/v1/chats/remote-chat-deleted ")),
                3 => {
                    assert!(request.starts_with("GET /api/v1/chats/remote-chat-deleted "));
                    update_started_tx.send(()).unwrap();
                    continue_update_rx.recv().unwrap();
                }
                _ => unreachable!(),
            }
            let body = if index == 2 { "{}" } else { CHAT };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    let base_url = format!("http://{address}");
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "remote-chat-deleted")
        .await
        .unwrap();
    app.attach_conversation_to_instance(imported.id, instance_id)
        .unwrap();
    app.rename_conversation(imported.id, "Local update")
        .unwrap();
    let repository = SqliteRepository::open(&database_cleanup.0).unwrap();
    let initial_base = repository
        .load_sync_base(&instance_id.to_string(), imported.id)
        .unwrap()
        .unwrap();
    let deletion_path = database_cleanup.0.clone();
    let remote_chat_id = "remote-chat-deleted".to_owned();
    let deletion_writer = thread::spawn(move || {
        update_started_rx.recv().unwrap();
        let mut repository = SqliteRepository::open(deletion_path).unwrap();
        repository
            .record_incoming_remote_deletion(
                &instance_id.to_string(),
                imported.id,
                &remote_chat_id,
                20,
            )
            .unwrap();
        continue_update_tx.send(()).unwrap();
    });

    let upload_error = app
        .sync_openwebui_conversation(instance_id, imported.id)
        .await
        .unwrap_err();
    deletion_writer.join().unwrap();
    let requests = server.join().unwrap();
    let final_base = repository
        .load_sync_base(&instance_id.to_string(), imported.id)
        .unwrap()
        .unwrap();

    assert_eq!(
        upload_error.to_string(),
        "this conversation has a confirmed remote deletion; upload is blocked"
    );
    assert_eq!(initial_base, final_base);
    assert!(app
        .incoming_remote_deletion(instance_id, imported.id)
        .unwrap()
        .is_some());
    assert_eq!(requests.len(), 4);
    assert_eq!(
        repository
            .load_conversation(imported.id)
            .unwrap()
            .unwrap()
            .title,
        "Local update"
    );
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn reconciliation_marks_recovered_openwebui_generation_active_on_remote() {
    let (base_url, server) = start_task_reconciliation_server();
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let mut conversation = app
        .import_openwebui_chat(instance_id, "remote-chat-reconcile")
        .await
        .unwrap();
    let parent_id = conversation.active_message_id;
    let assistant_id = app
        .append_message(
            &mut conversation,
            parent_id,
            MessageRole::Assistant,
            vec![ContentBlock::Text("partial remote answer".into())],
            None,
            None,
        )
        .unwrap();
    app.start_generation(
        &mut conversation,
        assistant_id,
        GenerationRoute::OpenWebUi,
        "dead-owner",
    )
    .unwrap();
    assert_eq!(app.recover_stale_generations(|_| false).unwrap(), 1);

    let reconciled = app
        .reconcile_openwebui_generation_tasks(instance_id, conversation.id)
        .await
        .unwrap();
    let queued = app
        .process_next_openwebui_sync(instance_id, 120_000)
        .await
        .unwrap()
        .unwrap();
    let server_requests = server.join().unwrap();

    let assistant = reconciled
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();
    assert_eq!(
        assistant.generation_state(),
        Some(GenerationState::Interrupted)
    );
    assert_eq!(
        assistant.metadata.get("generation.remote_task_status"),
        Some(&"active".to_owned())
    );
    assert_eq!(
        assistant.content_blocks,
        vec![ContentBlock::Text("partial remote answer".into())]
    );
    assert_eq!(queued.state, SyncQueueState::Pending);
    assert!(server_requests[1].starts_with("GET /api/v1/chats/remote-chat-reconcile/runs "));
    assert!(server_requests[2].starts_with("GET /api/v1/chats/remote-chat-reconcile/runs "));
    assert!(server_requests
        .iter()
        .all(|request| !request.starts_with("POST ")));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn reconciliation_imports_remote_completion_after_task_stops() {
    let (base_url, server) = start_completed_task_reconciliation_server(true);
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let mut conversation = app
        .import_openwebui_chat(instance_id, "remote-chat-reconcile")
        .await
        .unwrap();
    let parent_id = conversation.active_message_id;
    let assistant_id = app
        .append_message(
            &mut conversation,
            parent_id,
            MessageRole::Assistant,
            vec![ContentBlock::Text("partial remote answer".into())],
            None,
            None,
        )
        .unwrap();
    conversation
        .messages
        .last_mut()
        .unwrap()
        .remote_mappings
        .insert(instance_id.to_string(), "remote-assistant".into());
    app.start_generation(
        &mut conversation,
        assistant_id,
        GenerationRoute::OpenWebUi,
        "dead-owner",
    )
    .unwrap();
    let mut repository = SqliteRepository::open(&database_cleanup.0).unwrap();
    let item = repository
        .claim_next_sync(&instance_id.to_string(), i64::MAX - 10_000, 1_000)
        .unwrap()
        .unwrap();
    repository.mark_sync_completed(&item).unwrap();
    assert_eq!(app.recover_stale_generations(|_| false).unwrap(), 1);

    let reconciled = app.reconcile_openwebui_chats(instance_id).await.unwrap();
    let requests = server.join().unwrap();
    let assistant = reconciled[0]
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();

    assert_eq!(
        assistant.content_blocks,
        vec![ContentBlock::Text(
            "Remote answer completed after restart".into()
        )]
    );
    assert_eq!(
        assistant.generation_state(),
        Some(GenerationState::Completed)
    );
    assert!(requests[2].starts_with("GET /api/v1/chats/remote-chat-reconcile/runs "));
    assert!(requests.iter().all(|request| !request.starts_with("POST ")));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn reconciliation_reports_a_paused_ask_user_generation_and_postpones_upload() {
    // Open WebUI pauses a run on its built-in `ask_user` tool: the run listing
    // is empty and the stored assistant stays `done:false` with a pending
    // `function_call`. An empty listing alone used to mean "no task", which made
    // the app offer a retry and upload over the paused turn.
    let (base_url, server) = start_paused_ask_user_reconciliation_server();
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let mut conversation = app
        .import_openwebui_chat(instance_id, "remote-chat-reconcile")
        .await
        .unwrap();
    let parent_id = conversation.active_message_id;
    let assistant_id = app
        .append_message(
            &mut conversation,
            parent_id,
            MessageRole::Assistant,
            vec![ContentBlock::Text("partial remote answer".into())],
            None,
            None,
        )
        .unwrap();
    conversation
        .messages
        .last_mut()
        .unwrap()
        .remote_mappings
        .insert(instance_id.to_string(), "remote-assistant".into());
    app.start_generation(
        &mut conversation,
        assistant_id,
        GenerationRoute::OpenWebUi,
        "dead-owner",
    )
    .unwrap();
    assert_eq!(app.recover_stale_generations(|_| false).unwrap(), 1);

    let reconciled = app
        .reconcile_openwebui_generation_tasks(instance_id, conversation.id)
        .await
        .unwrap();
    let assistant = reconciled
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();
    assert_eq!(
        assistant
            .metadata
            .get("generation.remote_task_status")
            .map(String::as_str),
        Some(owuichy_app_core::REMOTE_TASK_AWAITING_INPUT)
    );
    assert_eq!(
        assistant.content_blocks,
        vec![ContentBlock::Text("partial remote answer".into())]
    );
    assert_eq!(
        assistant.generation_state(),
        Some(GenerationState::Interrupted)
    );

    let processed = app
        .process_next_openwebui_sync(instance_id, 1_000)
        .await
        .unwrap()
        .expect("the interrupted generation leaves a queued upsert");
    assert_eq!(processed.state, SyncQueueState::Pending);
    assert!(
        processed
            .last_error
            .as_deref()
            .is_some_and(|error| error.contains("has not settled")),
        "unexpected queue error: {:?}",
        processed.last_error
    );

    let requests = server.join().unwrap();
    assert!(requests.iter().all(|request| !request.starts_with("POST ")));
    assert!(
        requests
            .iter()
            .filter(|request| request.starts_with("GET /api/v1/chats/remote-chat-reconcile/runs "))
            .count()
            >= 2
    );
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn reconcile_one_chat_imports_remote_completion_without_listing_other_chats() {
    let (base_url, server) = start_completed_task_reconciliation_server(false);
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let mut conversation = app
        .import_openwebui_chat(instance_id, "remote-chat-reconcile")
        .await
        .unwrap();
    let parent_id = conversation.active_message_id;
    let assistant_id = app
        .append_message(
            &mut conversation,
            parent_id,
            MessageRole::Assistant,
            vec![ContentBlock::Text("partial remote answer".into())],
            None,
            None,
        )
        .unwrap();
    conversation
        .messages
        .last_mut()
        .unwrap()
        .remote_mappings
        .insert(instance_id.to_string(), "remote-assistant".into());
    app.start_generation(
        &mut conversation,
        assistant_id,
        GenerationRoute::OpenWebUi,
        "dead-owner",
    )
    .unwrap();
    let mut repository = SqliteRepository::open(&database_cleanup.0).unwrap();
    let item = repository
        .claim_next_sync(&instance_id.to_string(), i64::MAX - 10_000, 1_000)
        .unwrap()
        .unwrap();
    repository.mark_sync_completed(&item).unwrap();
    assert_eq!(app.recover_stale_generations(|_| false).unwrap(), 1);

    let reconciled = app
        .reconcile_openwebui_chat(instance_id, conversation.id)
        .await
        .unwrap();
    let requests = server.join().unwrap();
    let assistant = reconciled
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();

    assert_eq!(
        assistant.content_blocks,
        vec![ContentBlock::Text(
            "Remote answer completed after restart".into()
        )]
    );
    assert_eq!(
        assistant.generation_state(),
        Some(GenerationState::Completed)
    );
    assert!(requests[1].starts_with("GET /api/v1/chats/remote-chat-reconcile/runs "));
    assert!(requests[2].starts_with("GET /api/v1/chats/remote-chat-reconcile "));
    assert!(requests
        .iter()
        .all(|request| !request.starts_with("GET /api/v1/chats/ ")));
    assert!(requests.iter().all(|request| !request.starts_with("POST ")));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn reconcile_openwebui_chat_rejects_wrong_instance_and_unmapped_targets() {
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance("http://127.0.0.1:1");
    let mut repository = SqliteRepository::open(&database_cleanup.0).unwrap();

    let mut wrong_instance = Conversation::new("Wrong instance target");
    wrong_instance.sync_instance_id = Some(Uuid::new_v4().to_string());
    wrong_instance
        .remote_mappings
        .insert(instance_id.to_string(), "remote-wrong-instance".into());
    repository.save_conversation(&wrong_instance).unwrap();

    let mut unmapped = Conversation::new("Unmapped target");
    unmapped.sync_instance_id = Some(instance_id.to_string());
    repository.save_conversation(&unmapped).unwrap();
    drop(repository);

    assert!(matches!(
        app.reconcile_openwebui_chat(instance_id, wrong_instance.id)
            .await,
        Err(AppCoreError::ConversationNotSynced)
    ));
    assert!(matches!(
        app.reconcile_openwebui_chat(instance_id, unmapped.id).await,
        Err(AppCoreError::OpenWebUiChatNotSynchronized)
    ));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn reconcile_openwebui_chat_propagates_missing_remote_without_recording_deletion() {
    let (base_url, server) = start_missing_exact_chat_server();
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let mut conversation = app
        .import_openwebui_chat(instance_id, "remote-chat-missing")
        .await
        .unwrap();
    app.attach_conversation_to_instance(conversation.id, instance_id)
        .unwrap();
    let parent_id = conversation.active_message_id;
    let assistant_id = app
        .append_message(
            &mut conversation,
            parent_id,
            MessageRole::Assistant,
            vec![ContentBlock::Text("partial remote answer".into())],
            None,
            None,
        )
        .unwrap();
    conversation
        .messages
        .last_mut()
        .unwrap()
        .remote_mappings
        .insert(instance_id.to_string(), "remote-assistant".into());
    app.start_generation(
        &mut conversation,
        assistant_id,
        GenerationRoute::OpenWebUi,
        "dead-owner",
    )
    .unwrap();
    assert_eq!(app.recover_stale_generations(|_| false).unwrap(), 1);

    let mut repository = SqliteRepository::open(&database_cleanup.0).unwrap();
    let item = repository
        .claim_next_sync(&instance_id.to_string(), i64::MAX - 10_000, 1_000)
        .unwrap()
        .unwrap();
    repository.mark_sync_completed(&item).unwrap();
    drop(repository);

    let error = app
        .reconcile_openwebui_chat(instance_id, conversation.id)
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        AppCoreError::OpenWebUi(OpenWebUiError::HttpStatus { status: 404, .. })
    ));
    assert!(app
        .incoming_remote_deletion(instance_id, conversation.id)
        .unwrap()
        .is_none());
    let recovered = app.load_conversation(conversation.id).unwrap().unwrap();
    let assistant = recovered
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();
    assert_eq!(
        assistant.generation_state(),
        Some(GenerationState::Interrupted)
    );
    assert_eq!(
        assistant
            .metadata
            .get("generation.remote_task_status")
            .map(String::as_str),
        Some("inactive")
    );
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 4);
    assert!(requests[1].starts_with("GET /api/v1/chats/remote-chat-missing/runs "));
    assert!(requests[2].starts_with("GET /api/v1/chats/remote-chat-missing "));
    assert!(requests[3].starts_with("GET /api/v1/chats/remote-chat-missing "));
    assert!(requests
        .iter()
        .all(|request| !request.starts_with("GET /api/v1/chats/ ")));
    assert!(requests.iter().all(|request| !request.starts_with("POST ")));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn task_lookup_preserves_local_edits_made_while_request_is_in_flight() {
    let (request_seen_tx, request_seen_rx) = tokio::sync::oneshot::channel();
    let (resume_tx, resume_rx) = std::sync::mpsc::channel();
    let (base_url, server) = start_delayed_task_lookup_server(request_seen_tx, resume_rx);
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let mut conversation = app
        .import_openwebui_chat(instance_id, "remote-chat-reconcile")
        .await
        .unwrap();
    let parent_id = conversation.active_message_id;
    let assistant_id = app
        .append_message(
            &mut conversation,
            parent_id,
            MessageRole::Assistant,
            vec![ContentBlock::Text("partial remote answer".into())],
            None,
            None,
        )
        .unwrap();
    app.start_generation(
        &mut conversation,
        assistant_id,
        GenerationRoute::OpenWebUi,
        "dead-owner",
    )
    .unwrap();
    app.recover_stale_generations(|_| false).unwrap();

    let reconciliation = app.reconcile_openwebui_generation_tasks(instance_id, conversation.id);
    tokio::pin!(reconciliation);
    tokio::select! {
        _ = request_seen_rx => {},
        result = &mut reconciliation => panic!("task lookup unexpectedly finished: {result:?}"),
    }

    let mut repository = SqliteRepository::open(&database_cleanup.0).unwrap();
    let mut edited = repository
        .load_conversation(conversation.id)
        .unwrap()
        .unwrap();
    edited.title = "Edited during task lookup".into();
    edited.updated_at_ms += 1;
    repository.save_conversation(&edited).unwrap();
    resume_tx.send(()).unwrap();

    let reconciled = reconciliation.await.unwrap();
    let requests = server.join().unwrap();
    assert_eq!(reconciled.title, "Edited during task lookup");
    assert_eq!(
        reconciled.messages[1]
            .metadata
            .get("generation.remote_task_status"),
        Some(&"inactive".to_owned())
    );
    assert_eq!(requests.len(), 2);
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
        .attach_conversation_to_instance(conversation.id, instance_id)
        .unwrap();

    let processed = app
        .process_next_openwebui_sync(instance_id, 30_000)
        .await
        .unwrap()
        .unwrap();
    let requests = server.join().unwrap();
    let stored = app.load_conversation(conversation.id).unwrap().unwrap();
    let base = SqliteRepository::open(&_database_cleanup.0)
        .unwrap()
        .load_sync_base(&instance_id.to_string(), conversation.id)
        .unwrap();

    assert_eq!(processed.state, SyncQueueState::Completed);
    assert!(base.is_some());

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
    let refreshed = app
        .import_openwebui_chat(instance_id, "remote-chat-imported")
        .await
        .unwrap();
    let requests = server.join().unwrap();
    let stored = app
        .load_conversation_by_remote_mapping(instance_id, "remote-chat-imported")
        .unwrap()
        .unwrap();
    let base = SqliteRepository::open(&_database_cleanup.0)
        .unwrap()
        .load_sync_base(&instance_id.to_string(), imported.id)
        .unwrap();

    assert_eq!(requests.len(), 2);
    assert!(requests
        .iter()
        .all(|request| request.starts_with("GET /api/v1/chats/remote-chat-imported ")));
    let (base_json, _) = base.unwrap();
    let base_value: Value = serde_json::from_str(&base_json).unwrap();
    assert_eq!(
        base_value["chat"]["history"]["messages"]["remote-message-1"]["content"],
        "Remote question refreshed"
    );
    assert_eq!(stored.id, imported.id);
    assert_eq!(refreshed.id, imported.id);
    assert_eq!(
        stored.messages[0].remote_mappings[&instance_id.to_string()],
        "remote-message-1"
    );
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn remote_create_server_error_requires_resolution_without_losing_local_conversation() {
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
    app.attach_conversation_to_instance(conversation_id, instance_id)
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
    assert_eq!(processed.state, SyncQueueState::Conflict);
    assert_eq!(processed.attempt_count, 1);
    assert!(processed.last_error.as_deref().unwrap().contains("outcome"));
    assert_eq!(processed.next_attempt_at_ms, queued.next_attempt_at_ms);
    assert_eq!(stored.id, conversation_id);
    assert_eq!(stored.messages.len(), 1);
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn ambiguous_remote_create_is_blocked_instead_of_automatically_retried() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let request = read_request(&mut stream);
        drop(stream);
        request
    });
    let base_url = format!("http://{address}");
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let mut conversation = app.create_conversation("Ambiguous create").unwrap();
    app.append_message(
        &mut conversation,
        None,
        MessageRole::User,
        vec![ContentBlock::Text("Keep this local work".into())],
        None,
        None,
    )
    .unwrap();
    let conversation_id = conversation.id;
    app.attach_conversation_to_instance(conversation_id, instance_id)
        .unwrap();
    let queued = app
        .enqueue_openwebui_sync(instance_id, conversation_id)
        .unwrap();

    let processed = app
        .process_next_openwebui_sync(instance_id, 30_000)
        .await
        .unwrap()
        .unwrap();
    let request = server.join().unwrap();
    let stored = app.load_conversation(conversation_id).unwrap().unwrap();

    assert!(request.starts_with("POST /api/v1/chats/new "));
    assert_eq!(processed.id, queued.id);
    assert_eq!(processed.state, SyncQueueState::Conflict);
    assert!(processed.last_error.as_deref().unwrap().contains("outcome"));
    assert!(stored.remote_mappings.is_empty());
    assert_eq!(stored.messages.len(), 1);
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn remote_create_recovery_after_restart_conflicts_without_posting_again() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_millis(250);
        while Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => return read_request(&mut stream),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("mock listener failed: {error}"),
            }
        }
        String::new()
    });
    let base_url = format!("http://{address}");
    let database_path = std::env::temp_dir().join(format!(
        "omarchy-openwebui-create-recovery-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _database_cleanup = TemporaryDatabase(database_path.clone());
    let mut app = AppCore::open(&database_path).unwrap();
    let instance = app
        .save_openwebui_instance(
            "Mock Open WebUI",
            &base_url,
            OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
        )
        .unwrap();
    let _credential_cleanup = CredentialCleanup(instance.credential_id);
    let mut conversation = app
        .create_conversation("Ambiguous create recovery")
        .unwrap();
    app.append_message(
        &mut conversation,
        None,
        MessageRole::User,
        vec![ContentBlock::Text("Preserve this local turn".into())],
        None,
        None,
    )
    .unwrap();
    let conversation_id = conversation.id;
    app.attach_conversation_to_instance(conversation_id, instance.id)
        .unwrap();
    let queued = app
        .enqueue_openwebui_sync(instance.id, conversation_id)
        .unwrap();
    drop(app);

    let mut repository = SqliteRepository::open(&database_path).unwrap();
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let claimed = repository
        .claim_next_sync(&instance.id.to_string(), now_ms, 1)
        .unwrap()
        .unwrap();
    assert_eq!(claimed.id, queued.id);
    assert!(repository.mark_remote_create_started(&claimed).unwrap());
    let mut edited = repository
        .load_conversation(conversation_id)
        .unwrap()
        .unwrap();
    edited.title = "Edited while recovering".into();
    let reenqueued = repository
        .save_conversation_and_enqueue_sync(&edited, &instance.id.to_string(), 2)
        .unwrap();
    assert_eq!(reenqueued.id, queued.id);
    assert!(repository.remote_create_started(queued.id).unwrap());
    drop(repository);
    // Let the 1ms lease from the crashed worker expire before the restart.
    thread::sleep(Duration::from_millis(5));

    let mut restarted_app = AppCore::open(&database_path).unwrap();
    let recovered = restarted_app
        .process_next_openwebui_sync(instance.id, 30_000)
        .await
        .unwrap()
        .unwrap();
    let request = server.join().unwrap();
    let stored = restarted_app
        .load_conversation(conversation_id)
        .unwrap()
        .unwrap();

    assert!(request.is_empty(), "unexpected remote request: {request}");
    assert_eq!(recovered.state, SyncQueueState::Conflict);
    assert!(recovered
        .last_error
        .as_deref()
        .unwrap()
        .contains("outcome is unknown"));
    assert!(restarted_app
        .incoming_remote_deletion(instance.id, conversation_id)
        .unwrap()
        .is_none());
    assert!(stored.remote_mappings.is_empty());
    assert_eq!(stored.title, "Edited while recovering");
    assert_eq!(stored.messages.len(), 1);
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn remote_create_crash_after_server_acceptance_does_not_post_again_after_restart() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (first_post_tx, first_post_rx) = mpsc::channel();
    let (shutdown_tx, shutdown_rx) = mpsc::channel();
    let server = thread::spawn(move || {
        let (mut first_stream, _) = listener.accept().unwrap();
        first_stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let first_request = read_request(&mut first_stream);
        first_post_tx.send(first_request.clone()).unwrap();
        let mut requests = vec![first_request];
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if shutdown_rx.try_recv().is_ok() || Instant::now() >= deadline {
                break;
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    requests.push(read_request(&mut stream));
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("mock listener failed: {error}"),
            }
        }
        drop(first_stream);
        requests
    });
    let base_url = format!("http://{address}");
    let database_path = std::env::temp_dir().join(format!(
        "omarchy-openwebui-create-kill-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _database_cleanup = TemporaryDatabase(database_path.clone());
    let mut app = AppCore::open(&database_path).unwrap();
    let instance = app
        .save_openwebui_instance(
            "Mock Open WebUI",
            &base_url,
            OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
        )
        .unwrap();
    let _credential_cleanup = CredentialCleanup(instance.credential_id);
    let mut conversation = app.create_conversation("Create crash recovery").unwrap();
    app.append_message(
        &mut conversation,
        None,
        MessageRole::User,
        vec![ContentBlock::Text("Preserve after lost response".into())],
        None,
        None,
    )
    .unwrap();
    let conversation_id = conversation.id;
    app.attach_conversation_to_instance(conversation_id, instance.id)
        .unwrap();
    let queued = app
        .enqueue_openwebui_sync(instance.id, conversation_id)
        .unwrap();
    drop(app);

    let mut child = SyncWorkerChild(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "remote_create_worker_child_waits_for_create_response",
                "--nocapture",
            ])
            .env(REMOTE_CREATE_DB_ENV, &database_path)
            .env(REMOTE_CREATE_INSTANCE_ENV, instance.id.to_string())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let accepted_request = first_post_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("mock server should receive the first create POST");
    assert!(accepted_request.starts_with("POST /api/v1/chats/new "));
    child.0.kill().unwrap();
    assert!(!child.0.wait().unwrap().success());
    thread::sleep(Duration::from_millis(10));

    let mut restarted_app = AppCore::open(&database_path).unwrap();
    let recovered = restarted_app
        .process_next_openwebui_sync(instance.id, 30_000)
        .await
        .unwrap()
        .expect("restarted worker should resolve the expired lease");
    shutdown_tx.send(()).unwrap();
    let requests = server.join().unwrap();
    let stored = restarted_app
        .load_conversation(conversation_id)
        .unwrap()
        .unwrap();
    let repository = SqliteRepository::open(&database_path).unwrap();

    assert_eq!(requests.len(), 1, "recovery sent a duplicate request");
    assert_eq!(requests[0], accepted_request);
    assert_eq!(recovered.id, queued.id);
    assert_eq!(recovered.state, SyncQueueState::Conflict);
    assert!(recovered
        .last_error
        .as_deref()
        .unwrap()
        .contains("outcome is unknown"));
    assert!(repository.remote_create_started(queued.id).unwrap());
    assert!(stored.remote_mappings.is_empty());
    assert_eq!(stored.messages.len(), 1);
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn remote_append_edit_rename_and_branch_since_common_base_creates_conflict() {
    let (base_url, server) = start_conflict_server();
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let mut imported = app
        .import_openwebui_chat(instance_id, "remote-chat-conflict")
        .await
        .unwrap();
    let local_parent = imported.active_message_id;
    let local_message_id = app
        .append_message(
            &mut imported,
            local_parent,
            MessageRole::User,
            vec![ContentBlock::Text("Unsynced local work".into())],
            None,
            None,
        )
        .unwrap();
    let queue_item = app
        .openwebui_sync_status(instance_id, imported.id)
        .unwrap()
        .unwrap();

    let processed = app
        .process_next_openwebui_sync(instance_id, 30_000)
        .await
        .unwrap()
        .unwrap();
    let requests = server.join().unwrap();
    let still_local = app.load_conversation(imported.id).unwrap().unwrap();

    assert_eq!(requests.len(), 2);
    assert!(requests[0].starts_with("GET /api/v1/chats/remote-chat-conflict "));
    assert!(requests[1].starts_with("GET /api/v1/chats/remote-chat-conflict "));
    assert_eq!(processed.id, queue_item.id);
    assert_eq!(processed.state, SyncQueueState::Conflict);
    assert_eq!(
        processed.last_error.as_deref(),
        Some("Remote chat changed or has no saved base; re-import or review before retrying")
    );
    assert_eq!(still_local.messages.len(), 2);
    assert!(still_local
        .messages
        .iter()
        .any(|message| message.id == local_message_id
            && message.content_blocks == vec![ContentBlock::Text("Unsynced local work".into())]));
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
    assert_eq!(recovered_local.messages.len(), 2);
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn mapped_sync_retries_after_outage_and_resumes_when_remote_returns() {
    let (base_url, address, import_server) = start_one_shot_import_server();
    let (mut app, _database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "remote-chat-existing")
        .await
        .unwrap();
    let import_request = import_server.join().unwrap();
    assert!(import_request.starts_with("GET /api/v1/chats/remote-chat-existing "));

    app.rename_conversation(imported.id, "Updated after reconnect")
        .unwrap();
    let retried = app
        .process_next_openwebui_sync(instance_id, 30_000)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(retried.state, SyncQueueState::Pending);
    assert_eq!(retried.attempt_count, 1);
    assert_eq!(
        retried.last_error.as_deref(),
        Some("Open WebUI connection unavailable")
    );

    let resume_server = start_reconnected_update_server(address);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let retry_delay_ms = retried.next_attempt_at_ms.saturating_sub(now_ms).max(0) as u64;
    thread::sleep(Duration::from_millis(retry_delay_ms + 20));

    let completed = app
        .process_next_openwebui_sync(instance_id, 30_000)
        .await
        .unwrap()
        .unwrap();
    let requests = resume_server.join().unwrap();
    assert_eq!(completed.id, retried.id);
    assert_eq!(completed.state, SyncQueueState::Completed);
    assert_eq!(completed.attempt_count, 2);
    assert_eq!(requests.len(), 3);
    assert!(requests[0].starts_with("GET /api/v1/chats/remote-chat-existing "));
    assert!(requests[1].starts_with("POST /api/v1/chats/remote-chat-existing "));
    assert!(requests[2].starts_with("GET /api/v1/chats/remote-chat-existing "));
    let payload: Value =
        serde_json::from_str(requests[1].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(payload["chat"]["title"], "Updated after reconnect");
    assert_eq!(
        app.load_conversation(imported.id).unwrap().unwrap().title,
        "Updated after reconnect"
    );
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn unchanged_remote_snapshot_allows_best_effort_update_and_refreshes_base() {
    let (base_url, server) = start_existing_update_server();
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "remote-chat-existing")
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
    let stored = app.load_conversation(imported.id).unwrap().unwrap();
    let base = SqliteRepository::open(&database_cleanup.0)
        .unwrap()
        .load_sync_base(&instance_id.to_string(), imported.id)
        .unwrap()
        .unwrap();

    assert_eq!(processed.id, queue_item.id);
    assert_eq!(processed.state, SyncQueueState::Completed);
    assert_eq!(requests.len(), 4);
    assert!(requests[0].starts_with("GET /api/v1/chats/remote-chat-existing "));
    assert!(requests[1].starts_with("GET /api/v1/chats/remote-chat-existing "));
    assert!(requests[2].starts_with("POST /api/v1/chats/remote-chat-existing "));
    assert!(requests[3].starts_with("GET /api/v1/chats/remote-chat-existing "));
    assert_eq!(
        stored.remote_mappings[&instance_id.to_string()],
        "remote-chat-existing"
    );
    let base_json: Value = serde_json::from_str(&base.0).unwrap();
    assert_eq!(base_json["id"], "remote-chat-existing");
    assert_eq!(
        base_json["chat"]["history"]["currentId"],
        "remote-message-1"
    );
    assert!(stored.active_message_id.is_some());
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn mapped_update_preserves_remote_metadata_on_every_branch_after_reopen() {
    let (base_url, server) = start_metadata_server(None);
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "metadata-chat")
        .await
        .unwrap();
    drop(app);
    let mut app = AppCore::open(&database_cleanup.0).unwrap();
    app.rename_conversation(imported.id, "Local rename")
        .unwrap();
    let processed = app
        .process_next_openwebui_sync(instance_id, 30_000)
        .await
        .unwrap()
        .unwrap();
    let requests = server.join().unwrap();
    let payload: Value =
        serde_json::from_str(requests[2].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    let base = metadata_chat();

    assert_eq!(processed.state, SyncQueueState::Completed);
    assert_eq!(payload["chat"]["params"], base["chat"]["params"]);
    assert_eq!(payload["chat"]["files"], base["chat"]["files"]);
    assert_eq!(payload["chat"]["vendor_chat"], base["chat"]["vendor_chat"]);
    assert_eq!(payload["chat"]["models"], base["chat"]["models"]);
    assert_eq!(payload["chat"]["history"], base["chat"]["history"]);
    assert_eq!(payload["chat"]["title"], "Local rename");
    for key in ["meta", "pinned", "folder_id", "archived", "share_id", "id"] {
        assert!(
            payload.get(key).is_none(),
            "do not replay server-owned outer field {key}"
        );
    }
    let repository = SqliteRepository::open(&database_cleanup.0).unwrap();
    let (saved, _) = repository
        .load_sync_base(&instance_id.to_string(), imported.id)
        .unwrap()
        .unwrap();
    let saved: Value = serde_json::from_str(&saved).unwrap();
    for key in ["meta", "pinned", "folder_id", "archived", "share_id"] {
        assert_eq!(saved[key], base[key]);
    }
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn same_ids_with_changed_readback_content_conflicts_without_advancing_base() {
    let (base_url, server) = start_metadata_server(Some(|remote| {
        remote["chat"]["history"]["messages"]["alternative"]["content"] =
            json!("Unexpected rewrite");
    }));
    let (mut app, database_cleanup, _credential_cleanup, instance_id) =
        app_with_instance(&base_url);
    let imported = app
        .import_openwebui_chat(instance_id, "metadata-chat")
        .await
        .unwrap();
    app.rename_conversation(imported.id, "Keep local rename")
        .unwrap();
    let processed = app
        .process_next_openwebui_sync(instance_id, 30_000)
        .await
        .unwrap()
        .unwrap();
    let requests = server.join().unwrap();

    assert_eq!(requests.len(), 4);
    assert_eq!(processed.state, SyncQueueState::Conflict);
    let stored = app.load_conversation(imported.id).unwrap().unwrap();
    assert_eq!(stored.title, "Keep local rename");
    assert_eq!(stored.messages, imported.messages);
    let (base, _) = SqliteRepository::open(&database_cleanup.0)
        .unwrap()
        .load_sync_base(&instance_id.to_string(), imported.id)
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&base).unwrap(),
        metadata_chat()
    );
}
