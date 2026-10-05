use futures_util::StreamExt;
use omarchy_owui_openwebui_protocol::{
    OpenWebUiAuth, OpenWebUiClient, OpenWebUiCompletionRequest, OpenWebUiError,
};
use omarchy_owui_secret_storage::SecretValue;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[tokio::test]
async fn streams_search_completion_deltas_from_authenticated_openwebui_endpoint() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        loop {
            let mut chunk = [0; 1024];
            let length = socket.read(&mut chunk).await.unwrap();
            assert_ne!(length, 0);
            request.extend_from_slice(&chunk[..length]);
            if let Some(header_end) = request.windows(4).position(|part| part == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&request[..header_end]);
                let content_length = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().unwrap())
                    })
                    .unwrap();
                if request.len() >= header_end + 4 + content_length {
                    break;
                }
            }
        }
        let request = String::from_utf8_lossy(&request);
        assert!(request.starts_with("POST /api/chat/completions HTTP/1.1"));
        assert!(request
            .to_ascii_lowercase()
            .contains("authorization: bearer "));
        let body = request.split_once("\r\n\r\n").unwrap().1;
        let payload: serde_json::Value = serde_json::from_str(body.trim_end_matches('\0')).unwrap();
        assert_eq!(payload["stream"], true);
        assert_eq!(payload["features"]["web_search"], true);
        assert_eq!(payload["chat_id"], "remote-chat");

        let event_stream = concat!(
            r#"data: {"choices":[{"delta":{"content":"Search "}}]}"#,
            "\n\n",
            r#"data: {"choices":[{"delta":{"content":"answer"}}]}"#,
            "\n\n",
            "data: [DONE]\n\n"
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            event_stream.len(),
            event_stream
        );
        socket.write_all(response.as_bytes()).await.unwrap();
    });
    let client = OpenWebUiClient::new(
        &format!("http://{address}"),
        OpenWebUiAuth::ApiKey(SecretValue::new("test-api-key")),
    )
    .unwrap();
    let messages = vec![json!({"role":"user", "content":"find current facts"})];
    let request = OpenWebUiCompletionRequest::web_search(
        "model-a",
        "remote-chat",
        "assistant-id",
        "session-id",
        &messages,
        &messages[0],
    );
    let mut stream = client.stream_web_search_completion(request).await.unwrap();
    let mut content = String::new();
    while let Some(delta) = stream.next().await {
        content.push_str(&delta.unwrap().content.unwrap_or_default());
    }

    assert_eq!(content, "Search answer");
    server.await.unwrap();
}

#[tokio::test]
async fn rejects_non_sse_success_responses_instead_of_returning_an_empty_stream() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0; 4096];
        let _ = socket.read(&mut request).await.unwrap();
        let body = r#"{"error":"completion unavailable"}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        socket.write_all(response.as_bytes()).await.unwrap();
    });
    let client = OpenWebUiClient::new(
        &format!("http://{address}"),
        OpenWebUiAuth::ApiKey(SecretValue::new("test-api-key")),
    )
    .unwrap();
    let messages = vec![json!({"role":"user", "content":"query"})];
    let request = OpenWebUiCompletionRequest::web_search(
        "model-a",
        "remote-chat",
        "assistant-id",
        "session-id",
        &messages,
        &messages[0],
    );
    let result = client.stream_web_search_completion(request).await;
    let Err(OpenWebUiError::UnexpectedCompletionJson {
        fields,
        contains_choices,
        contains_error,
    }) = result
    else {
        panic!("expected sanitized JSON response error");
    };
    assert_eq!(fields, vec!["error"]);
    assert!(!contains_choices);
    assert!(contains_error);
    server.await.unwrap();
}
