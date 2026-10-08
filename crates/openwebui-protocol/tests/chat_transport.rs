use omarchy_owui_openwebui_protocol::{OpenWebUiAuth, OpenWebUiClient, OpenWebUiError};
use omarchy_owui_secret_storage::SecretValue;
use serde_json::json;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::{self, JoinHandle};
use std::time::Duration;

fn start_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let mut requests = Vec::new();
        for response_body in [
            r#"{"id":"remote-chat-1"}"#,
            r#"{"id":"remote-chat-1","chat":{"title":"Test","history":{"currentId":null,"messages":{}}}}"#,
            r#"{"ok":true}"#,
            r#"{"ok":true}"#,
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            requests.push(read_request(&mut stream));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_delete_status_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, reason) in [(200, "OK"), (404, "Not Found")] {
            let (mut stream, _) = listener.accept().unwrap();
            requests.push(read_request(&mut stream));
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn start_get_chat_status_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, reason) in [
            (404, "Not Found"),
            (410, "Gone"),
            (403, "Forbidden"),
            (503, "Service Unavailable"),
        ] {
            let (mut stream, _) = listener.accept().unwrap();
            requests.push(read_request(&mut stream));
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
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

#[tokio::test]
async fn creates_reads_back_and_updates_a_chat_with_authenticated_rest_calls() {
    let (base_url, server) = start_server();
    let client = OpenWebUiClient::new(
        &base_url,
        OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
    )
    .unwrap();
    let payload = json!({"chat":{"title":"Test","history":{"currentId":null,"messages":{}}}});

    let created = client.create_chat(&payload).await.unwrap();
    let chat_id = created["id"].as_str().unwrap();
    let fetched = client.get_chat(chat_id).await.unwrap();
    client.update_chat(chat_id, &payload).await.unwrap();
    client.delete_chat(chat_id).await.unwrap();
    let requests = server.join().unwrap();

    assert_eq!(fetched["id"], "remote-chat-1");
    assert!(requests[0].starts_with("POST /api/v1/chats/new "));
    assert_eq!(
        requests[1].lines().next(),
        Some("GET /api/v1/chats/remote-chat-1 HTTP/1.1")
    );
    assert_eq!(
        requests[2].lines().next(),
        Some("POST /api/v1/chats/remote-chat-1 HTTP/1.1")
    );
    assert_eq!(
        requests[3].lines().next(),
        Some("DELETE /api/v1/chats/remote-chat-1 HTTP/1.1")
    );
    for request in requests {
        assert!(request
            .to_ascii_lowercase()
            .contains("authorization: bearer synthetic-api-key"));
    }
}

#[tokio::test]
async fn delete_chat_distinguishes_absence_from_success() {
    let (base_url, server) = start_delete_status_server();
    let client = OpenWebUiClient::new(
        &base_url,
        OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
    )
    .unwrap();

    client.delete_chat("remote-chat-1").await.unwrap();
    assert!(matches!(
        client.delete_chat("remote-chat-1").await,
        Err(OpenWebUiError::HttpStatus { status: 404, .. })
    ));
    let requests = server.join().unwrap();
    assert!(requests
        .iter()
        .all(|request| request.starts_with("DELETE /api/v1/chats/remote-chat-1 ")));
}

#[tokio::test]
async fn get_chat_if_exists_only_treats_not_found_responses_as_absence() {
    let (base_url, server) = start_get_chat_status_server();
    let client = OpenWebUiClient::new(
        &base_url,
        OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
    )
    .unwrap();

    assert_eq!(
        client.get_chat_if_exists("remote-chat-1").await.unwrap(),
        None
    );
    assert_eq!(
        client.get_chat_if_exists("remote-chat-1").await.unwrap(),
        None
    );
    assert!(matches!(
        client.get_chat_if_exists("remote-chat-1").await,
        Err(OpenWebUiError::HttpStatus { status: 403, .. })
    ));
    assert!(matches!(
        client.get_chat_if_exists("remote-chat-1").await,
        Err(OpenWebUiError::HttpStatus { status: 503, .. })
    ));
    let requests = server.join().unwrap();
    assert!(requests
        .iter()
        .all(|request| request.starts_with("GET /api/v1/chats/remote-chat-1 ")));
}

#[tokio::test]
async fn lists_all_chat_pages_with_folders_and_pinned_chats_included() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let mut requests = Vec::new();
        let first_page = serde_json::to_string(
            &(0..60)
                .map(|index| json!({"id": format!("chat-{index}")}))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        for (page, body) in [(1, first_page), (2, r#"[{"id":"chat-60"}]"#.to_owned())] {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_request(&mut stream);
            assert!(request.starts_with(&format!("GET /api/v1/chats/?page={page}&")));
            requests.push(request);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(), body
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
        requests
    });
    let client = OpenWebUiClient::new(
        &format!("http://{address}"),
        OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
    )
    .unwrap();

    let chats = client.list_chats().await.unwrap();
    let requests = server.join().unwrap();

    assert_eq!(chats.len(), 61);
    assert_eq!(chats.last().unwrap()["id"], "chat-60");
    assert!(requests.iter().all(|request| request
        .to_ascii_lowercase()
        .contains("authorization: bearer ")));
    assert!(requests
        .iter()
        .all(|request| request.contains("include_folders=true")));
    assert!(requests
        .iter()
        .all(|request| request.contains("include_pinned=true")));
}

#[tokio::test]
async fn rejects_chat_list_entries_without_ids_instead_of_returning_partial_results() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let request = read_request(&mut stream);
        assert!(request.starts_with("GET /api/v1/chats/?page=1&"));
        let body = r#"[{"id":"chat-1"},{"title":"missing-id"}]"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(), body
        );
        stream.write_all(response.as_bytes()).unwrap();
    });
    let client = OpenWebUiClient::new(
        &format!("http://{address}"),
        OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
    )
    .unwrap();

    assert!(matches!(
        client.list_chats().await,
        Err(OpenWebUiError::MissingRemoteChatId)
    ));
    server.join().unwrap();
}
