//! Regression coverage for generations that do not look like a plain stream:
//! Open WebUI pauses a run on its built-in `ask_user` tool (no run is listed
//! while it waits for the browser), and a chat-backed acknowledgement can be
//! followed by an empty run listing while content is still being written.
//!
//! The wire shapes here are sanitized copies of what Open WebUI 0.14.3 returns
//! for the managed test instance in `docs/test-instance.md`.

use futures_util::StreamExt;
use owuichy_openwebui_protocol::{
    classify_openwebui_generation, observe_openwebui_generation, OpenWebUiAuth, OpenWebUiClient,
    OpenWebUiCompletionRequest, OpenWebUiError, OpenWebUiGenerationStatus, OpenWebUiTaskTiming,
};
use owuichy_secret_storage::SecretValue;
use serde_json::{json, Value};
use std::time::Duration;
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

struct Step {
    route: &'static str,
    /// Delay before answering, so the client's poll cadence is deterministic.
    delay: Duration,
    body: String,
}

fn step(route: &'static str, delay_ms: u64, body: Value) -> Step {
    Step {
        route,
        delay: Duration::from_millis(delay_ms),
        body: body.to_string(),
    }
}

async fn serve(listener: TcpListener, steps: Vec<Step>) {
    for step in steps {
        let (mut socket, _) = listener.accept().await.unwrap();
        let request = read_request(&mut socket).await;
        assert!(
            request.starts_with(step.route),
            "unexpected request route, expected {}: {}",
            step.route,
            request.lines().next().unwrap_or_default()
        );
        tokio::time::sleep(step.delay).await;
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            step.body.len(),
            step.body
        );
        socket.write_all(response.as_bytes()).await.unwrap();
    }
}

fn ack(run_id: &str) -> Value {
    json!({"status": true, "run_ids": [run_id], "chat_id": "remote-chat"})
}

fn runs(run_ids: &[&str]) -> Value {
    json!({"run_ids": run_ids})
}

fn chat_record(content: &str, done: bool, output: Option<Value>) -> Value {
    let mut message = json!({
        "id": "assistant-id",
        "parentId": "user-id",
        "childrenIds": [],
        "role": "assistant",
        "content": content,
        "model": "test/slow-stream",
        "done": done,
        "timestamp": 1_797_931_000,
    });
    if let Some(output) = output {
        message["output"] = output;
    }
    json!({
        "id": "remote-chat",
        "chat": {
            "title": "probe",
            "models": ["test/slow-stream"],
            "history": {
                "currentId": "assistant-id",
                "messages": {"assistant-id": message},
            },
        },
    })
}

/// The stored assistant record while Open WebUI waits for a browser answer
/// (captured from 0.14.3: `done:false`, pending `function_call`, empty runs).
fn paused_ask_user_output() -> Value {
    json!([{
        "type": "function_call",
        "id": "call_test_1",
        "call_id": "call_test_1",
        "name": "ask_user",
        "arguments": "{\"questions\":[{\"id\":\"q1\",\"header\":\"Test question 1\",\"question\":\"Which option should the test choose?\",\"options\":[{\"label\":\"First option\",\"description\":\"Recommended choice.\"},{\"label\":\"Second option\",\"description\":\"Alternative choice.\"}],\"allow_other\":true}],\"allow_other\":true,\"timeout_ms\":120000}",
        "status": "pending",
        "tool_id": "builtin:ask_user",
        "tool_type": "builtin",
    }])
}

fn test_client(base_url: &str) -> OpenWebUiClient {
    OpenWebUiClient::new(
        base_url,
        OpenWebUiAuth::ApiKey(SecretValue::new("test-api-key")),
    )
    .unwrap()
    .with_task_timing(OpenWebUiTaskTiming {
        poll_interval: Duration::from_millis(20),
        settle_window: Duration::from_millis(250),
        total_timeout: Duration::from_secs(30),
    })
}

fn request() -> OpenWebUiCompletionRequest<'static> {
    static MESSAGES: [Value; 0] = [];
    static USER: Value = Value::Null;
    OpenWebUiCompletionRequest::chat(
        "test/slow-stream",
        "remote-chat",
        "assistant-id",
        "session-id",
        &MESSAGES,
        &USER,
    )
}

#[tokio::test]
async fn ask_user_pause_is_reported_as_waiting_for_the_browser() {
    // Pre-fix the empty run listing made the client stop with
    // `MissingAssistantContent`, which the app rendered as "response ended
    // locally; the remote task may still be running" while Open WebUI was in
    // fact waiting for the browser answer.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/", listener.local_addr().unwrap());
    let server = tokio::spawn(serve(
        listener,
        vec![
            step("POST /api/chat/completions", 0, ack("run-1")),
            step("GET /api/v1/chats/remote-chat/runs", 0, runs(&["run-1"])),
            step(
                "GET /api/v1/chats/remote-chat",
                0,
                chat_record("", false, None),
            ),
            // Open WebUI stages the ask_user call and drops the run while the
            // browser has not answered yet.
            step("GET /api/v1/chats/remote-chat/runs", 0, runs(&[])),
            step(
                "GET /api/v1/chats/remote-chat",
                0,
                chat_record("", false, Some(paused_ask_user_output())),
            ),
        ],
    ));

    let client = test_client(&base_url);
    let mut stream = client.stream_chat_completion(request()).await.unwrap();
    let error = loop {
        match stream.next().await {
            Some(Ok(delta)) => {
                assert!(delta.content.is_none(), "a paused run has no content yet");
            }
            Some(Err(error)) => break error,
            None => panic!("the stream ended without reporting the pause"),
        }
    };
    server.await.unwrap();

    match error {
        OpenWebUiError::AwaitingUserInput { tool } => assert_eq!(tool, "ask_user"),
        other => panic!("expected an ask_user pause, got {other}"),
    }
}

#[tokio::test]
async fn empty_run_listing_does_not_end_a_generation_that_still_writes_content() {
    // A chat-backed acknowledgement can be followed by an empty run listing
    // while Open WebUI is still writing. Ending locally there loses output and
    // produces the "ended locally" transcript message.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/", listener.local_addr().unwrap());
    let server = tokio::spawn(serve(
        listener,
        vec![
            step("POST /api/chat/completions", 0, ack("run-1")),
            step("GET /api/v1/chats/remote-chat/runs", 0, runs(&["run-1"])),
            step(
                "GET /api/v1/chats/remote-chat",
                0,
                chat_record("", false, None),
            ),
            // The run listing is empty from here on, but content keeps arriving
            // for longer than the settle window.
            step("GET /api/v1/chats/remote-chat/runs", 150, runs(&[])),
            step(
                "GET /api/v1/chats/remote-chat",
                0,
                chat_record("Scripted ", false, None),
            ),
            step("GET /api/v1/chats/remote-chat/runs", 150, runs(&[])),
            step(
                "GET /api/v1/chats/remote-chat",
                0,
                chat_record("Scripted test ", false, None),
            ),
            step("GET /api/v1/chats/remote-chat/runs", 150, runs(&[])),
            step(
                "GET /api/v1/chats/remote-chat",
                0,
                chat_record("Scripted test reply.", true, None),
            ),
        ],
    ));

    let client = test_client(&base_url);
    let mut stream = client.stream_chat_completion(request()).await.unwrap();
    let mut content = String::new();
    while let Some(delta) = stream.next().await {
        let delta = delta.expect("a slow old-chat generation must not fail the stream");
        if let Some(text) = delta.content {
            if delta.replace {
                content = text;
            } else {
                content.push_str(&text);
            }
        }
    }
    server.await.unwrap();

    assert_eq!(content, "Scripted test reply.");
}

#[tokio::test]
async fn partial_output_of_a_run_that_stops_reporting_is_kept() {
    // No run and no completion signal: the stream must not hang forever, but it
    // must keep the partial text and end without claiming a failure.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/", listener.local_addr().unwrap());
    let server = tokio::spawn(serve(
        listener,
        vec![
            step("POST /api/chat/completions", 0, ack("run-1")),
            step("GET /api/v1/chats/remote-chat/runs", 0, runs(&["run-1"])),
            step(
                "GET /api/v1/chats/remote-chat",
                0,
                chat_record("Partial answer", false, None),
            ),
            step("GET /api/v1/chats/remote-chat/runs", 0, runs(&[])),
            step(
                "GET /api/v1/chats/remote-chat",
                0,
                chat_record("Partial answer", false, None),
            ),
            step("GET /api/v1/chats/remote-chat/runs", 300, runs(&[])),
            step(
                "GET /api/v1/chats/remote-chat",
                0,
                chat_record("Partial answer", false, None),
            ),
        ],
    ));

    let client = test_client(&base_url);
    let mut stream = client.stream_chat_completion(request()).await.unwrap();
    let mut content = String::new();
    while let Some(delta) = stream.next().await {
        let delta = delta.expect("stalled content must be preserved, not failed");
        if let Some(text) = delta.content {
            content.push_str(&text);
        }
    }
    server.await.unwrap();

    assert_eq!(content, "Partial answer");
}

#[test]
fn paused_ask_user_record_is_classified_as_awaiting_input() {
    let paused = chat_record("", false, Some(paused_ask_user_output()));
    let observation = observe_openwebui_generation(&paused, "assistant-id");
    assert!(!observation.done);
    assert!(observation.content.is_empty());
    assert_eq!(observation.awaiting_tool.as_deref(), Some("ask_user"));
    assert_eq!(
        classify_openwebui_generation(Some(&[]), &observation),
        OpenWebUiGenerationStatus::AwaitingInput {
            tool: "ask_user".to_owned()
        }
    );
    // A listed run always wins; the browser answer has not been processed yet.
    assert_eq!(
        classify_openwebui_generation(Some(&["run-1".to_owned()]), &observation),
        OpenWebUiGenerationStatus::Running
    );
}

#[test]
fn answered_or_completed_records_are_not_pauses() {
    let answered = json!([{
        "type": "function_call",
        "id": "call_test_1",
        "call_id": "call_test_1",
        "name": "ask_user",
        "status": "completed",
    }, {
        "type": "function_call_output",
        "id": "fco_1",
        "call_id": "call_test_1",
        "output": [{"type": "input_text", "text": "{\"answers\":[{\"id\":\"q1\",\"choice\":\"First option\"}]}"}],
        "status": "completed",
    }]);
    let resumed = chat_record("", false, Some(answered.clone()));
    let observation = observe_openwebui_generation(&resumed, "assistant-id");
    assert_eq!(observation.awaiting_tool, None);
    assert_eq!(
        classify_openwebui_generation(Some(&[]), &observation),
        OpenWebUiGenerationStatus::Unconfirmed
    );

    // Waiting on the browser answer for a call that already has its output is
    // not a pause either.
    let mut pending_with_output = paused_ask_user_output();
    pending_with_output.as_array_mut().unwrap()[0]["status"] = json!("pending");
    let mut items = pending_with_output.as_array().unwrap().clone();
    items.push(json!({
        "type": "function_call_output",
        "id": "fco_1",
        "call_id": "call_test_1",
        "output": [{"type": "input_text", "text": "answered"}],
        "status": "completed",
    }));
    let observation = observe_openwebui_generation(
        &chat_record("", false, Some(Value::Array(items))),
        "assistant-id",
    );
    assert_eq!(observation.awaiting_tool, None);

    let finished = chat_record("Done", true, Some(answered));
    let observation = observe_openwebui_generation(&finished, "assistant-id");
    assert_eq!(
        classify_openwebui_generation(Some(&[]), &observation),
        OpenWebUiGenerationStatus::Completed
    );
}

#[test]
fn missing_assistant_message_is_unconfirmed_not_a_pause() {
    let empty = json!({"id": "remote-chat", "chat": {"history": {"messages": {}}}});
    let observation = observe_openwebui_generation(&empty, "assistant-id");
    assert!(!observation.done);
    assert_eq!(observation.awaiting_tool, None);
    assert_eq!(
        classify_openwebui_generation(Some(&[]), &observation),
        OpenWebUiGenerationStatus::Unconfirmed
    );
}
