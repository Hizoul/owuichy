use futures_util::StreamExt;
use owuichy_openwebui_protocol::{OpenWebUiAuth, OpenWebUiClient, OpenWebUiCompletionRequest};
use owuichy_secret_storage::SecretValue;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn read_request(socket: &mut TcpStream) -> String {
    let mut request = Vec::new();
    loop {
        let mut chunk = [0; 1024];
        let count = socket.read(&mut chunk).await.unwrap();
        assert!(count > 0, "peer closed before sending a complete request");
        request.extend_from_slice(&chunk[..count]);
        if let Some(header_end) = request.windows(4).position(|window| window == b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&request[..header_end]);
            let content_length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap_or(0);
            if request.len() >= header_end + 4 + content_length {
                return String::from_utf8(request).unwrap();
            }
        }
    }
}

fn chat_response(content: &str) -> Value {
    json!( {
        "id": "remote-chat",
        "chat": {
            "history": {
                "messages": {
                    "assistant-id": {
                        "id": "assistant-id",
                        "role": "assistant",
                        "content": content
                    }
                }
            }
        }
    })
}

/// The same assistant record with Open WebUI's completion flag set.
fn completed_chat_response(content: &str) -> Value {
    json!({
        "id": "remote-chat",
        "chat": {
            "history": {
                "messages": {
                    "assistant-id": {
                        "id": "assistant-id",
                        "role": "assistant",
                        "content": content,
                        "done": true
                    }
                }
            }
        }
    })
}

#[tokio::test]
async fn task_ack_streams_incremental_chat_record_updates_until_tasks_finish() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let steps = [
            (
                "POST /api/chat/completions",
                json!({"status":true,"task_ids":["task-1"],"chat_id":"remote-chat"}).to_string(),
            ),
            (
                "GET /api/v1/chats/remote-chat/runs",
                json!({"task_ids":["task-1"]}).to_string(),
            ),
            (
                "GET /api/v1/chats/remote-chat",
                chat_response("Hello").to_string(),
            ),
            (
                "GET /api/v1/chats/remote-chat/runs",
                json!({"task_ids":["task-1"]}).to_string(),
            ),
            (
                "GET /api/v1/chats/remote-chat",
                chat_response("Search answer").to_string(),
            ),
            (
                "GET /api/v1/chats/remote-chat/runs",
                json!({"task_ids":[]}).to_string(),
            ),
            (
                "GET /api/v1/chats/remote-chat",
                completed_chat_response("Search answer!").to_string(),
            ),
        ];
        for (prefix, body) in steps {
            let (mut socket, _) = listener.accept().await.unwrap();
            let request = read_request(&mut socket).await;
            assert!(request.starts_with(prefix), "unexpected request route");
            assert!(request
                .to_ascii_lowercase()
                .contains("authorization: bearer test-api-key"));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(), body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });

    let client = OpenWebUiClient::new(
        &base_url,
        OpenWebUiAuth::ApiKey(SecretValue::new("test-api-key")),
    )
    .unwrap();
    let messages = [json!({"role":"user","content":"Search the web"})];
    let request = OpenWebUiCompletionRequest::web_search(
        "search-model",
        "remote-chat",
        "assistant-id",
        "session-id",
        &messages,
        &messages[0],
    );
    let mut stream = client.stream_web_search_completion(request).await.unwrap();
    let mut content = String::new();
    let mut saw_replacement = false;
    while let Some(delta) = stream.next().await {
        let delta = delta.unwrap();
        if let Some(text) = delta.content {
            if delta.replace {
                content = text;
                saw_replacement = true;
            } else {
                content.push_str(&text);
            }
        }
    }
    assert_eq!(content, "Search answer!");
    assert!(saw_replacement);
    server.await.unwrap();
}

#[tokio::test]
async fn completes_from_message_done_flag_when_task_api_is_not_served() {
    // Open WebUI 0.14 answers the legacy task route with the web app's HTML, so
    // completion must come from the assistant message's `done` flag.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let html = "<!doctype html><html><body>app</body></html>";
        let chat = |content: &str, done: bool| {
            json!({
                "id": "remote-chat",
                "chat": {"history": {"messages": {"assistant-id": {
                    "id": "assistant-id",
                    "role": "assistant",
                    "content": content,
                    "done": done
                }}}}
            })
            .to_string()
        };
        let steps = [
            (
                "POST /api/chat/completions",
                "application/json",
                json!({"status":true,"run_ids":["run-1"],"chat_id":"remote-chat"}).to_string(),
            ),
            (
                "GET /api/v1/chats/remote-chat/runs",
                "text/html; charset=utf-8",
                html.to_owned(),
            ),
            (
                "GET /api/v1/chats/remote-chat",
                "application/json",
                chat("Hel", false),
            ),
            (
                "GET /api/v1/chats/remote-chat/runs",
                "text/html; charset=utf-8",
                html.to_owned(),
            ),
            (
                "GET /api/v1/chats/remote-chat",
                "application/json",
                chat("Hello", true),
            ),
        ];
        for (prefix, content_type, body) in steps {
            let (mut socket, _) = listener.accept().await.unwrap();
            let request = read_request(&mut socket).await;
            assert!(request.starts_with(prefix), "unexpected request route");
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(), body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });

    let client = OpenWebUiClient::new(
        &base_url,
        OpenWebUiAuth::ApiKey(SecretValue::new("test-api-key")),
    )
    .unwrap();
    let messages = [json!({"role":"user","content":"Search the web"})];
    let request = OpenWebUiCompletionRequest::web_search(
        "search-model",
        "remote-chat",
        "assistant-id",
        "session-id",
        &messages,
        &messages[0],
    );
    let mut stream = client.stream_web_search_completion(request).await.unwrap();
    let mut content = String::new();
    while let Some(delta) = stream.next().await {
        let delta = delta.expect("HTML task responses must not fail the stream");
        if let Some(text) = delta.content {
            if delta.replace {
                content = text;
            } else {
                content.push_str(&text);
            }
        }
    }
    assert_eq!(content, "Hello");
    server.await.unwrap();
}
