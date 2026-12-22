//! Opt-in scenario runs against the managed Open WebUI test instance.
//!
//! These tests exist to keep the pause/slow-stream contract honest against a
//! real server, but they need the disposable stack from
//! `scripts/owui-test-instance.sh` (no inference cost, synthetic credentials):
//!
//! ```sh
//! scripts/owui-test-instance.sh start
//! set -a; . .owui-test/env.sh; set +a
//! OWUI_LIVE_TESTS=1 cargo test -p owuichy-openwebui-protocol \
//!   --test owui_test_instance -- --ignored
//! ```
//!
//! Without `OWUI_TEST_URL` / `OWUI_TEST_API_KEY` they skip instead of failing.

use futures_util::StreamExt;
use owuichy_openwebui_protocol::{
    OpenWebUiAuth, OpenWebUiClient, OpenWebUiCompletionRequest, OpenWebUiError,
};
use owuichy_secret_storage::SecretValue;
use serde_json::{json, Value};
use std::time::Duration;

const USER_ONE: &str = "11111111-1111-4111-8111-111111111111";
const ASSISTANT_ONE: &str = "22222222-2222-4222-8222-222222222222";
const USER_TWO: &str = "33333333-3333-4333-8333-333333333333";
const ASSISTANT_TWO: &str = "44444444-4444-4444-8444-444444444444";

fn instance() -> Option<(String, String)> {
    if std::env::var("OWUI_LIVE_TESTS").as_deref() != Ok("1") {
        eprintln!("skipped: set OWUI_LIVE_TESTS=1 to run the managed-instance scenarios");
        return None;
    }
    let base = std::env::var("OWUI_TEST_URL").ok()?;
    let key = std::env::var("OWUI_TEST_API_KEY").ok()?;
    Some((base, key))
}

fn model(name: &str, fallback: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| fallback.to_owned())
}

fn client(base: &str, key: &str) -> OpenWebUiClient {
    OpenWebUiClient::new(
        base,
        OpenWebUiAuth::ApiKey(SecretValue::new(key.to_owned())),
    )
    .expect("valid test instance URL")
    .with_task_timing(owuichy_openwebui_protocol::OpenWebUiTaskTiming {
        poll_interval: Duration::from_millis(100),
        settle_window: Duration::from_secs(10),
        total_timeout: Duration::from_secs(180),
    })
}

/// A two-turn chat with an unfinished assistant placeholder, the same shape the
/// native client uploads before it asks for a completion.
async fn old_chat(client: &OpenWebUiClient, model: &str, title: &str) -> String {
    let timestamp = 1_797_931_000i64;
    let payload = json!({
        "chat": {
            "title": title,
            "models": [model],
            "history": {
                "currentId": ASSISTANT_TWO,
                "messages": {
                    USER_ONE: {
                        "id": USER_ONE,
                        "parentId": null,
                        "childrenIds": [ASSISTANT_ONE],
                        "role": "user",
                        "content": "first question",
                        "timestamp": timestamp
                    },
                    ASSISTANT_ONE: {
                        "id": ASSISTANT_ONE,
                        "parentId": USER_ONE,
                        "childrenIds": [USER_TWO],
                        "role": "assistant",
                        "content": "first answer",
                        "model": model,
                        "done": true,
                        "timestamp": timestamp + 1
                    },
                    USER_TWO: {
                        "id": USER_TWO,
                        "parentId": ASSISTANT_ONE,
                        "childrenIds": [ASSISTANT_TWO],
                        "role": "user",
                        "content": "third question",
                        "timestamp": timestamp + 2
                    },
                    ASSISTANT_TWO: {
                        "id": ASSISTANT_TWO,
                        "parentId": USER_TWO,
                        "childrenIds": [],
                        "role": "assistant",
                        "content": "",
                        "model": model,
                        "done": false,
                        "timestamp": timestamp + 3
                    }
                }
            }
        }
    });
    let response = client
        .create_chat(&payload)
        .await
        .expect("create the disposable test chat");
    response
        .get("id")
        .and_then(Value::as_str)
        .expect("stored chat id")
        .to_owned()
}

fn request<'a>(
    model: &'a str,
    chat_id: &'a str,
    messages: &'a [Value],
    user_message: &'a Value,
) -> OpenWebUiCompletionRequest<'a> {
    OpenWebUiCompletionRequest::chat(
        model,
        chat_id,
        ASSISTANT_TWO,
        "owui-test-session",
        messages,
        user_message,
    )
}

fn prompt_messages() -> Vec<Value> {
    vec![
        json!({"role": "user", "content": "first question"}),
        json!({"role": "assistant", "content": "first answer"}),
        json!({"role": "user", "content": "third question"}),
    ]
}

fn user_message() -> Value {
    json!({
        "id": USER_TWO,
        "parentId": ASSISTANT_ONE,
        "childrenIds": [ASSISTANT_TWO],
        "role": "user",
        "content": "third question"
    })
}

fn stored_assistant(chat: &Value) -> &Value {
    chat.pointer("/chat/history/messages")
        .and_then(|messages| messages.get(ASSISTANT_TWO))
        .expect("stored assistant message")
}

async fn configure_provider(config: Value) {
    let Some(provider) = std::env::var("OWUI_TEST_PROVIDER_URL").ok() else {
        return;
    };
    let response = reqwest::Client::new()
        .post(format!("{provider}/__control/config"))
        .json(&config)
        .send()
        .await
        .expect("provider control endpoint");
    assert!(response.status().is_success(), "provider rejected config");
}

#[tokio::test]
#[ignore = "requires the managed Open WebUI test instance and OWUI_LIVE_TESTS=1"]
async fn slow_stream_on_an_old_chat_persists_the_whole_reply() {
    let Some((base, key)) = instance() else {
        return;
    };
    configure_provider(json!({
        "slow_first_token_delay_s": 3,
        "slow_chunk_delay_s": 0.2,
        "chunk_count": 4
    }))
    .await;
    let client = client(&base, &key);
    let model = model("OWUI_TEST_MODEL_SLOW", "test/slow-stream");
    let chat_id = old_chat(&client, &model, "owui-test slow old chat").await;
    let messages = prompt_messages();
    let user = user_message();

    let mut stream = client
        .stream_chat_completion(request(&model, &chat_id, &messages, &user))
        .await
        .expect("chat-backed completion acknowledgement");
    let mut content = String::new();
    let mut deltas = 0usize;
    while let Some(delta) = stream.next().await {
        let delta = delta.expect("a slow old-chat stream must not fail");
        if let Some(text) = delta.content {
            deltas += 1;
            if delta.replace {
                content = text;
            } else {
                content.push_str(&text);
            }
        }
    }
    let chat = client.get_chat(&chat_id).await.expect("chat readback");
    let stored = stored_assistant(&chat);
    let stored_content = stored
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default();

    client.delete_chat(&chat_id).await.expect("cleanup");

    assert!(deltas > 0, "the stream produced no deltas");
    assert!(!content.trim().is_empty(), "the stream produced no text");
    assert_eq!(
        stored.get("done").and_then(Value::as_bool),
        Some(true),
        "the stored assistant should be finished: {stored}"
    );
    assert_eq!(
        content, stored_content,
        "streamed text must match the persisted reply"
    );
}

#[tokio::test]
#[ignore = "requires the managed Open WebUI test instance and OWUI_LIVE_TESTS=1"]
async fn ask_user_pause_is_visible_in_the_chat_record_and_runs() {
    let Some((base, key)) = instance() else {
        return;
    };
    let client = client(&base, &key);
    let model = model("OWUI_TEST_MODEL_ASK_USER", "test/ask-user");
    let chat_id = old_chat(&client, &model, "owui-test ask_user").await;
    let messages = prompt_messages();
    let user = user_message();

    let mut stream = client
        .stream_chat_completion(request(&model, &chat_id, &messages, &user))
        .await
        .expect("chat-backed completion acknowledgement");
    let mut error = None;
    while let Some(item) = stream.next().await {
        if let Err(stream_error) = item {
            error = Some(stream_error);
            break;
        }
    }
    // The paused run is not listed, so a client that only reads the run listing
    // used to end the turn locally after its settle window.
    let runs = client
        .list_chat_task_ids(&chat_id)
        .await
        .expect("run listing");
    let chat = client.get_chat(&chat_id).await.expect("chat readback");
    let stored = stored_assistant(&chat).clone();

    client.delete_chat(&chat_id).await.expect("cleanup");

    match error {
        Some(OpenWebUiError::AwaitingUserInput { tool }) => assert_eq!(tool, "ask_user"),
        other => panic!("expected the ask_user pause, got {other:?}"),
    }
    assert!(runs.is_empty(), "a paused run is not listed: {runs:?}");
    assert_eq!(stored.get("done").and_then(Value::as_bool), Some(false));
    let pending = stored
        .get("output")
        .and_then(Value::as_array)
        .and_then(|items| {
            items.iter().find(|item| {
                item.get("type").and_then(Value::as_str) == Some("function_call")
                    && item.get("name").and_then(Value::as_str) == Some("ask_user")
            })
        })
        .expect("pending ask_user function call")
        .clone();
    assert_eq!(
        pending.get("status").and_then(Value::as_str),
        Some("pending")
    );
    assert!(
        pending.get("arguments").is_some(),
        "the question arguments are stored: {pending}"
    );
}

#[tokio::test]
#[ignore = "requires the managed Open WebUI test instance and OWUI_LIVE_TESTS=1"]
async fn rest_chat_update_cannot_answer_a_paused_question() {
    // A native client cannot answer ask_user: the documented chat update drops
    // changes to an assistant message's `output`, so writing a
    // `function_call_output` there has no effect and resubmitting would start a
    // second model response instead of resuming the paused one.
    let Some((base, key)) = instance() else {
        return;
    };
    let client = client(&base, &key);
    let model = model("OWUI_TEST_MODEL_ASK_USER", "test/ask-user");
    let chat_id = old_chat(&client, &model, "owui-test ask_user answer surface").await;
    let messages = prompt_messages();
    let user = user_message();
    let mut stream = client
        .stream_chat_completion(request(&model, &chat_id, &messages, &user))
        .await
        .expect("chat-backed completion acknowledgement");
    while let Some(item) = stream.next().await {
        if item.is_err() {
            break;
        }
    }

    let mut chat = client.get_chat(&chat_id).await.expect("chat readback");
    let call = stored_assistant(&chat)["output"][0].clone();
    let call_id = call
        .get("call_id")
        .and_then(Value::as_str)
        .expect("ask_user call id")
        .to_owned();
    let Some(assistant) = chat
        .pointer_mut("/chat/history/messages")
        .and_then(|messages| messages.get_mut(ASSISTANT_TWO))
    else {
        panic!("stored assistant message");
    };
    assistant["output"].as_array_mut().unwrap().push(json!({
        "type": "function_call_output",
        "id": "fco_owui_test",
        "call_id": call_id,
        "output": [{"type": "input_text", "text": "{\"answers\":[{\"id\":\"q1\",\"choice\":\"First option\"}]}" }],
        "status": "completed"
    }));
    client
        .update_chat(&chat_id, &json!({"chat": chat["chat"]}))
        .await
        .expect("chat update is accepted");

    let after = client.get_chat(&chat_id).await.expect("chat readback");
    let stored = stored_assistant(&after).clone();
    client.delete_chat(&chat_id).await.expect("cleanup");

    let answered = stored
        .get("output")
        .and_then(Value::as_array)
        .map(|items| {
            items.iter().any(|item| {
                item.get("type").and_then(Value::as_str) == Some("function_call_output")
            })
        })
        .unwrap_or(false);
    assert!(
        !answered,
        "Open WebUI 0.14 ignores an assistant `output` written through the chat update: {stored}"
    );
    assert_eq!(stored.get("done").and_then(Value::as_bool), Some(false));
}
