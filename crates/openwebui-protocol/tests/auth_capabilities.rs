use omarchy_owui_openwebui_protocol::{OpenWebUiAuth, OpenWebUiClient};
use omarchy_owui_secret_storage::SecretValue;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::{self, JoinHandle};
use std::time::Duration;

fn start_mock_server(request_count: usize) -> (String, JoinHandle<Vec<String>>) {
    start_mock_server_with_config(
        request_count,
        r#"{"version":"0.11.4","features":{"web_search":true,"websocket":true}}"#,
    )
}

fn start_mock_server_with_config(
    request_count: usize,
    config: &'static str,
) -> (String, JoinHandle<Vec<String>>) {
    start_mock_server_with_permission_status(request_count, config, 200, true)
}

fn start_mock_server_with_permission_status(
    request_count: usize,
    config: &'static str,
    permission_status: u16,
    web_search_allowed: bool,
) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let base_url = format!("http://{address}");
    let worker = thread::spawn(move || {
        let mut requests = Vec::new();
        for _ in 0..request_count {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request(&mut stream);
            let permission_request = request.starts_with("GET /api/v1/auths/ ");
            let response_body = if request.starts_with("POST /api/v1/auths/signin ") {
                r#"{"token":"synthetic-jwt"}"#
            } else if request.starts_with("GET /api/config ") {
                config
            } else if request.starts_with("GET /api/models ") {
                r#"{"data":[{"id":"model-a","name":"Model A"},{"id":"model-b"}]}"#
            } else if permission_request {
                if web_search_allowed {
                    r#"{"role":"user","permissions":{"features":{"api_keys":true,"web_search":true}}}"#
                } else {
                    r#"{"role":"user","permissions":{"features":{"api_keys":true,"web_search":false}}}"#
                }
            } else {
                r#"{"error":"unexpected request"}"#
            };
            let response = format!(
                "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                if permission_request { permission_status } else { 200 },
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
async fn password_auth_discovers_models_and_server_capabilities() {
    let (base_url, server) = start_mock_server(3);
    let client = OpenWebUiClient::new(
        &base_url,
        OpenWebUiAuth::Password {
            email: "user@example.test".into(),
            password: SecretValue::new("synthetic-password"),
        },
    )
    .unwrap();

    let capabilities = client.discover_capabilities().await.unwrap();
    let requests = server.join().unwrap();

    assert_eq!(capabilities.version.as_deref(), Some("0.11.4"));
    assert_eq!(capabilities.web_search, Some(true));
    assert_eq!(capabilities.websocket, Some(true));
    assert_eq!(
        capabilities
            .models
            .iter()
            .map(|model| model.id.as_str())
            .collect::<Vec<_>>(),
        ["model-a", "model-b"]
    );
    assert_eq!(requests.len(), 3);
    assert!(requests[0].starts_with("POST /api/v1/auths/signin "));
    assert!(requests[1].starts_with("GET /api/config "));
    assert!(requests[2].starts_with("GET /api/models "));
    assert!(requests[1]
        .to_ascii_lowercase()
        .contains("authorization: bearer synthetic-jwt"));
    assert!(requests[2]
        .to_ascii_lowercase()
        .contains("authorization: bearer synthetic-jwt"));
    let login_body = requests[0].split("\r\n\r\n").nth(1).unwrap();
    let login: serde_json::Value = serde_json::from_str(login_body).unwrap();
    assert_eq!(login["email"], "user@example.test");
    assert_eq!(login["password"], "synthetic-password");
}

#[tokio::test]
async fn discovers_web_search_from_user_permissions_when_public_config_omits_it() {
    let (base_url, server) = start_mock_server_with_config(
        3,
        r#"{"version":"0.11.4","features":{"enable_websocket":true}}"#,
    );
    let client = OpenWebUiClient::new(
        &base_url,
        OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
    )
    .unwrap();

    let capabilities = client.discover_capabilities().await.unwrap();
    assert_eq!(capabilities.web_search, Some(true));
    let requests = server.join().unwrap();
    assert!(requests
        .iter()
        .any(|request| request.starts_with("GET /api/v1/auths/ ")));
}

#[tokio::test]
async fn effective_user_permission_can_override_a_disabled_public_search_flag() {
    let (base_url, server) = start_mock_server_with_permission_status(
        3,
        r#"{"version":"0.12.0","features":{"web_search":false}}"#,
        200,
        true,
    );
    let client = OpenWebUiClient::new(
        &base_url,
        OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
    )
    .unwrap();

    let capabilities = client.discover_capabilities().await.unwrap();
    let requests = server.join().unwrap();

    assert_eq!(capabilities.web_search, Some(true));
    assert!(requests
        .iter()
        .any(|request| request.starts_with("GET /api/v1/auths/ ")));
}

#[tokio::test]
async fn unavailable_optional_permissions_do_not_block_model_discovery() {
    for status in [403, 404] {
        let (base_url, server) = start_mock_server_with_permission_status(
            3,
            r#"{"version":"0.12.0","features":{"web_search":false}}"#,
            status,
            true,
        );
        let client = OpenWebUiClient::new(
            &base_url,
            OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
        )
        .unwrap();
        let capabilities = client.discover_capabilities().await.unwrap();
        assert_eq!(capabilities.web_search, None);
        assert_eq!(capabilities.models.len(), 2);
        assert_eq!(server.join().unwrap().len(), 3);
    }
}

#[tokio::test]
async fn denied_web_search_permission_remains_unavailable() {
    let (base_url, server) = start_mock_server_with_permission_status(
        3,
        r#"{"version":"0.11.4","features":{}}"#,
        200,
        false,
    );
    let client = OpenWebUiClient::new(
        &base_url,
        OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
    )
    .unwrap();
    assert_eq!(
        client.discover_capabilities().await.unwrap().web_search,
        Some(false)
    );
    assert_eq!(server.join().unwrap().len(), 3);
}

#[tokio::test]
async fn api_key_auth_uses_bearer_header_without_password_signin() {
    let (base_url, server) = start_mock_server(2);
    let client = OpenWebUiClient::new(
        &base_url,
        OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
    )
    .unwrap();

    let capabilities = client.discover_capabilities().await.unwrap();
    let requests = server.join().unwrap();

    assert_eq!(capabilities.models.len(), 2);
    assert_eq!(requests.len(), 2);
    assert!(requests[0].starts_with("GET /api/config "));
    assert!(requests[1].starts_with("GET /api/models "));
    assert!(requests[0]
        .to_ascii_lowercase()
        .contains("authorization: bearer synthetic-api-key"));
    assert!(requests[1]
        .to_ascii_lowercase()
        .contains("authorization: bearer synthetic-api-key"));
}

#[tokio::test]
async fn password_auth_reports_rejection_without_exposing_response_body() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _request = read_request(&mut stream);
        let body = r#"{"detail":"private server response"}"#;
        let response = format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(response.as_bytes()).unwrap();
    });
    let client = OpenWebUiClient::new(
        &format!("http://{address}"),
        OpenWebUiAuth::Password {
            email: "user@example.test".into(),
            password: SecretValue::new("synthetic-password"),
        },
    )
    .unwrap();

    let error = client.authenticate().await.unwrap_err();
    worker.join().unwrap();

    assert!(error.to_string().contains("HTTP 401"));
    assert!(!error.to_string().contains("private server response"));
}
