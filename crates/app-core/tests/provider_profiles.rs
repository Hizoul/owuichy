use omarchy_owui_app_core::AppCore;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use uuid::Uuid;

struct TemporaryDatabase(PathBuf);

fn start_models_server(body: &'static str) -> (String, JoinHandle<String>) {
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
        loop {
            let count = stream.read(&mut buffer).unwrap();
            if count == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..count]);
            if request.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(response.as_bytes()).unwrap();
        String::from_utf8_lossy(&request).into_owned()
    });
    (base_url, worker)
}

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn local_provider_profile_survives_reopen_without_a_secret_reference() {
    let path = std::env::temp_dir().join(format!("omarchy-profile-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());

    let profile = {
        let mut app = AppCore::open(&path).unwrap();
        app.save_provider_profile(
            "Local Ollama",
            "http://127.0.0.1:11434/v1",
            Some("nemotron-3-nano".into()),
            None,
        )
        .unwrap()
    };

    let app = AppCore::open(&path).unwrap();
    let profiles = app.list_provider_profiles().unwrap();

    assert!(profile.credential_id.is_none());
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0], profile);
}

#[tokio::test]
async fn app_core_discovers_models_from_saved_profile() {
    let (base_url, server) = start_models_server(r#"{"data":[{"id":"model-a"},{"id":"model-b"}]}"#);
    let path = std::env::temp_dir().join(format!("omarchy-discovery-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let profile = app
        .save_provider_profile("Mock provider", base_url, None, None)
        .unwrap();

    let models = app.discover_models(profile.id).await.unwrap();
    let request = server.join().unwrap();

    assert_eq!(
        models
            .iter()
            .map(|model| model.id.as_str())
            .collect::<Vec<_>>(),
        ["model-a", "model-b"]
    );
    assert!(request.starts_with("GET /v1/models "));
}
