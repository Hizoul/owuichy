use omarchy_owui_openwebui_protocol::{OpenWebUiAuth, OpenWebUiClient};
use omarchy_owui_secret_storage::SecretValue;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn read_http_request(socket: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    loop {
        let mut chunk = [0; 1024];
        let read = socket.read(&mut chunk).await.unwrap();
        assert!(read > 0);
        bytes.extend_from_slice(&chunk[..read]);
        if let Some(header_end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&bytes[..header_end]);
            let content_length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            if bytes.len() >= header_end + 4 + content_length {
                break;
            }
        }
    }
    String::from_utf8(bytes).unwrap()
}

#[tokio::test]
async fn stops_only_the_scoped_chat_task_and_reads_back_empty_task_list() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let responses = [
            (
                "POST /api/tasks/chat/chat-a/stop",
                json!({"status": true, "message": "stopped"}).to_string(),
            ),
            (
                "GET /api/tasks/chat/chat-a",
                json!({"task_ids": []}).to_string(),
            ),
        ];
        for (expected_path, body) in responses {
            let (mut socket, _) = listener.accept().await.unwrap();
            let request = read_http_request(&mut socket).await;
            assert!(request.contains(expected_path));
            assert!(request
                .to_ascii_lowercase()
                .contains("authorization: bearer synthetic-task-stop-key"));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });

    let client = OpenWebUiClient::new(
        &base_url,
        OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-task-stop-key")),
    )
    .unwrap();
    assert!(client.stop_chat_tasks("chat-a").await.unwrap());
    assert!(client
        .list_chat_task_ids("chat-a")
        .await
        .unwrap()
        .is_empty());
    server.await.unwrap();
}
