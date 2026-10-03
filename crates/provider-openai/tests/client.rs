use conversation_model::{ContentBlock, Conversation, MessageRole};
use futures_util::StreamExt;
use omarchy_owui_provider_openai::{ChatDelta, OpenAICompatibleProvider};
use omarchy_owui_secret_storage::SecretValue;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::{self, JoinHandle};
use std::time::Duration;

fn start_mock_server(body: &'static str) -> (String, JoinHandle<String>) {
    start_mock_server_with_content_type(body, "application/json")
}

fn start_mock_server_with_content_type(
    body: &'static str,
    content_type: &'static str,
) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let base_url = format!("http://{address}/v1");
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let request = read_request(&mut stream);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(response.as_bytes()).unwrap();
        request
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
    String::from_utf8_lossy(&request).into_owned()
}

#[tokio::test]
async fn discovers_models_from_the_openai_compatible_endpoint() {
    let (base_url, server) = start_mock_server(r#"{"data":[{"id":"model-a"},{"id":"model-b"}]}"#);
    let provider = OpenAICompatibleProvider::new(&base_url, None).unwrap();

    let models = provider.list_models().await.unwrap();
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

#[tokio::test]
async fn streams_chat_and_uses_only_the_active_branch() {
    const BODY: &str = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"Hello \"},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"world\"},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n"
    );
    let (base_url, server) = start_mock_server_with_content_type(BODY, "text/event-stream");
    let mut conversation = Conversation::new("Branch test");
    let user = conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Sibling".into())],
            None,
            None,
        )
        .unwrap();
    conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Selected".into())],
            None,
            None,
        )
        .unwrap();
    let provider =
        OpenAICompatibleProvider::new(&base_url, Some(SecretValue::new("synthetic-test-token")))
            .unwrap();

    let mut stream = provider
        .stream_chat("model-b", &conversation)
        .await
        .unwrap();
    let mut deltas = Vec::new();
    while let Some(delta) = stream.next().await {
        deltas.push(delta.unwrap());
    }
    let request = server.join().unwrap();

    let headers = request
        .split("\r\n\r\n")
        .next()
        .unwrap()
        .to_ascii_lowercase();
    assert!(headers.starts_with("post /v1/chat/completions "));
    assert!(headers.contains("authorization: bearer synthetic-test-token"));
    let request_body = request.split("\r\n\r\n").nth(1).unwrap();
    let request_json: serde_json::Value = serde_json::from_str(request_body).unwrap();
    assert_eq!(request_json["model"], "model-b");
    assert_eq!(request_json["stream"], true);
    let messages = request_json["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["content"], "Question");
    assert_eq!(messages[1]["content"], "Selected");
    assert_eq!(
        deltas,
        vec![
            ChatDelta {
                content: Some("Hello ".into()),
                reasoning: None,
                finish_reason: None,
            },
            ChatDelta {
                content: Some("world".into()),
                reasoning: None,
                finish_reason: None,
            },
            ChatDelta {
                content: None,
                reasoning: None,
                finish_reason: Some("stop".into()),
            },
        ]
    );
}
