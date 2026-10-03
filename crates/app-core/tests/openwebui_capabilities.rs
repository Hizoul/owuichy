use omarchy_owui_app_core::{AppCore, AppCoreError};
use omarchy_owui_openwebui_protocol::{OpenWebUiAuth, OpenWebUiCapabilities};
use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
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

struct CredentialCleanup {
    id: CredentialId,
}

impl Drop for CredentialCleanup {
    fn drop(&mut self) {
        let _ = KeyringSecretStore.delete(self.id);
    }
}

fn start_mock_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let base_url = format!("http://{address}");
    let worker = thread::spawn(move || {
        let mut requests = Vec::new();
        for _ in 0..3 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            let response_body = if request.starts_with("POST /api/v1/auths/signin ") {
                r#"{"token":"temporary-jwt"}"#
            } else if request.starts_with("GET /api/config ") {
                r#"{"version":"0.11.4","features":{"web_search":true,"websocket":true}}"#
            } else {
                r#"{"data":[{"id":"model-a"}]}"#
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
    (base_url, worker)
}

fn read_request(stream: &mut TcpStream) -> String {
    let mut request = Vec::new();
    let mut chunk = [0_u8; 2048];
    let mut expected_length = None;
    loop {
        let bytes_read = stream.read(&mut chunk).unwrap();
        if bytes_read == 0 {
            break;
        }
        request.extend_from_slice(&chunk[..bytes_read]);
        if expected_length.is_none() {
            if let Some(header_end) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&request[..header_end]);
                let body_length = headers
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .find_map(|(name, value)| {
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or_default();
                expected_length = Some(header_end + 4 + body_length);
            }
        }
        if expected_length.is_some_and(|length| request.len() >= length) {
            break;
        }
    }
    String::from_utf8_lossy(&request).into_owned()
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn app_core_saves_openwebui_credentials_and_discovers_capabilities() {
    let (base_url, server) = start_mock_server();
    let path = std::env::temp_dir().join(format!("omarchy-openwebui-{}.sqlite3", Uuid::new_v4()));
    let _database_cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let instance = app
        .save_openwebui_instance(
            "Mock Open WebUI",
            &base_url,
            OpenWebUiAuth::Password {
                email: "user@example.test".into(),
                password: SecretValue::new("synthetic-password"),
            },
        )
        .unwrap();
    let _credential_cleanup = CredentialCleanup {
        id: instance.credential_id,
    };
    let secret_store = KeyringSecretStore;
    secret_store.delete(instance.credential_id).unwrap();
    assert!(matches!(
        app.discover_openwebui_capabilities(instance.id).await,
        Err(AppCoreError::MissingCredential(id)) if id == instance.credential_id
    ));
    secret_store
        .store(
            instance.credential_id,
            &SecretValue::new("synthetic-password"),
        )
        .unwrap();

    let capabilities: OpenWebUiCapabilities = app
        .discover_openwebui_capabilities(instance.id)
        .await
        .unwrap();
    let requests = server.join().unwrap();
    let stored = app.load_openwebui_instance(instance.id).unwrap().unwrap();

    assert_eq!(capabilities.version.as_deref(), Some("0.11.4"));
    assert_eq!(capabilities.web_search, Some(true));
    assert_eq!(capabilities.websocket, Some(true));
    assert_eq!(capabilities.models[0].id, "model-a");
    assert_eq!(stored.server_version.as_deref(), Some("0.11.4"));
    assert_eq!(stored.model_ids, vec!["model-a"]);
    assert_eq!(requests.len(), 3);
    assert!(requests[0].starts_with("POST /api/v1/auths/signin "));
    assert!(requests[1]
        .to_ascii_lowercase()
        .contains("authorization: bearer temporary-jwt"));
}
