use conversation_model::{ContentBlock, Conversation, MessageRole, SyncPolicy};
use futures_util::StreamExt;
use omarchy_owui_app_core::AppCore;
use omarchy_owui_provider_openai::ChatDelta;
use omarchy_owui_secret_storage::CredentialId;
use omarchy_owui_storage::{
    OpenWebUiAuthMode, OpenWebUiInstance, SqliteRepository, SyncQueueState,
};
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

fn start_stream_server(body: &'static str) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let base_url = format!("http://{address}/v1");
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut request = Vec::new();
        let mut buffer = [0_u8; 2048];
        let mut expected_length = None;
        loop {
            let count = stream.read(&mut buffer).unwrap();
            if count == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..count]);
            if expected_length.is_none() {
                if let Some(header_end) =
                    request.windows(4).position(|window| window == b"\r\n\r\n")
                {
                    let headers = String::from_utf8_lossy(&request[..header_end]);
                    let content_length = headers
                        .lines()
                        .filter_map(|line| line.split_once(':'))
                        .find_map(|(name, value)| {
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or_default();
                    expected_length = Some(header_end + 4 + content_length);
                }
            }
            if expected_length.is_some_and(|length| request.len() >= length) {
                break;
            }
        }
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(response.as_bytes()).unwrap();
        String::from_utf8_lossy(&request).into_owned()
    });
    (base_url, worker)
}

#[tokio::test]
async fn app_core_streams_with_saved_default_model() {
    const BODY: &str = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"OK\"},\"finish_reason\":null}]}\n\n",
        "data: [DONE]\n\n"
    );
    let (base_url, server) = start_stream_server(BODY);
    let path = std::env::temp_dir().join(format!("omarchy-stream-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let profile = app
        .save_provider_profile(
            "Mock provider",
            base_url,
            Some("profile-default".into()),
            None,
        )
        .unwrap();
    let mut conversation = Conversation::new("Direct stream");
    conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Say OK".into())],
            None,
            None,
        )
        .unwrap();

    let mut stream = app
        .stream_chat(profile.id, "selected-model", &conversation)
        .await
        .unwrap();
    let mut deltas = Vec::new();
    while let Some(delta) = stream.next().await {
        deltas.push(delta.unwrap());
    }
    let request = server.join().unwrap();

    assert!(request.starts_with("POST /v1/chat/completions "));
    assert!(request.contains("\"model\":\"selected-model\""));
    assert!(deltas.contains(&ChatDelta {
        content: Some("OK".into()),
        reasoning: None,
        finish_reason: None,
    }));
}

#[tokio::test]
async fn direct_hybrid_stream_continues_while_openwebui_sync_is_offline() {
    const BODY: &str = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"offline-safe\"},\"finish_reason\":null}]}\n\n",
        "data: [DONE]\n\n"
    );
    let (provider_url, provider_server) = start_stream_server(BODY);
    let path =
        std::env::temp_dir().join(format!("omarchy-hybrid-offline-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());

    let unavailable_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let unavailable_address = unavailable_listener.local_addr().unwrap();
    drop(unavailable_listener);
    assert!(TcpStream::connect_timeout(&unavailable_address, Duration::from_millis(100)).is_err());

    let instance_id = Uuid::new_v4();
    let mut repository = SqliteRepository::open(&path).unwrap();
    repository
        .save_openwebui_instance(&OpenWebUiInstance {
            id: instance_id,
            name: "Offline sync target".into(),
            base_url: format!("http://{unavailable_address}"),
            email: None,
            auth_mode: OpenWebUiAuthMode::ApiKey,
            credential_id: CredentialId::new(),
            server_version: None,
            web_search: None,
            websocket: None,
            model_ids: Vec::new(),
            created_at_ms: 1,
            updated_at_ms: 1,
        })
        .unwrap();
    drop(repository);

    let mut app = AppCore::open(&path).unwrap();
    let profile = app
        .save_provider_profile(
            "Local direct provider",
            provider_url,
            Some("local-model".into()),
            None,
        )
        .unwrap();
    let mut conversation = app.create_conversation("Hybrid during outage").unwrap();
    conversation = app
        .set_conversation_sync_policy(conversation.id, SyncPolicy::Synced, Some(instance_id))
        .unwrap();
    let user_message = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Continue locally".into())],
            None,
            None,
        )
        .unwrap();

    let mut stream = app
        .stream_chat(profile.id, "local-model", &conversation)
        .await
        .unwrap();
    let mut content = String::new();
    while let Some(delta) = stream.next().await {
        content.push_str(delta.unwrap().content.as_deref().unwrap_or_default());
    }
    let request = provider_server.join().unwrap();
    let pending_sync = app
        .openwebui_sync_status(instance_id, conversation.id)
        .unwrap()
        .unwrap();

    assert!(request.starts_with("POST /v1/chat/completions "));
    assert!(request.contains("Continue locally"));
    assert_eq!(content, "offline-safe");
    assert!(conversation
        .messages
        .iter()
        .any(|message| message.id == user_message));
    assert_eq!(pending_sync.state, SyncQueueState::Pending);
}
