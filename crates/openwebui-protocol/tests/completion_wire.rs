use omarchy_owui_openwebui_protocol::{parse_chat_completion, OpenWebUiCompletionRequest};
use serde_json::json;

#[test]
fn web_search_completion_request_carries_required_openwebui_fields() {
    let messages = vec![json!({"role":"user", "content":"Find the current release"})];
    let user_message = json!({"id":"user-1", "role":"user", "content":"Find the current release"});
    let request = OpenWebUiCompletionRequest::web_search(
        "model-a",
        "chat-1",
        "assistant-1",
        "session-1",
        &messages,
        &user_message,
    );
    let wire = serde_json::to_value(request).unwrap();

    assert_eq!(wire["model"], "model-a");
    assert_eq!(wire["messages"], json!(messages));
    assert_eq!(wire["stream"], true);
    assert_eq!(wire["chat_id"], "chat-1");
    assert_eq!(wire["id"], "assistant-1");
    assert_eq!(wire["user_message"], user_message);
    assert_eq!(wire["session_id"], "session-1");
    assert_eq!(wire["features"]["web_search"], true);
    assert_eq!(wire["background_tasks"]["title_generation"], true);
    assert_eq!(wire["background_tasks"]["tags_generation"], false);
    assert_eq!(wire["background_tasks"]["follow_up_generation"], false);
}

#[test]
fn ordinary_completion_request_uses_the_same_stream_contract_without_search() {
    let messages = vec![json!({"role":"user", "content":"Explain this code"})];
    let user_message = json!({"id":"user-2", "role":"user", "content":"Explain this code"});
    let request = OpenWebUiCompletionRequest::chat(
        "model-a",
        "chat-1",
        "assistant-2",
        "session-2",
        &messages,
        &user_message,
    );
    let wire = serde_json::to_value(request).unwrap();

    assert_eq!(wire["stream"], true);
    assert_eq!(wire["chat_id"], "chat-1");
    assert_eq!(wire["id"], "assistant-2");
    assert_eq!(wire["user_message"], user_message);
    assert_eq!(wire["session_id"], "session-2");
    assert_eq!(wire["features"]["web_search"], false);
    assert_eq!(wire["background_tasks"]["title_generation"], true);
}

#[test]
fn parses_non_streaming_chat_completion_and_rejects_missing_assistant_content() {
    let response = json!({"choices":[{"message":{"role":"assistant", "content":"OK"}}]});
    assert_eq!(parse_chat_completion(&response).unwrap(), "OK");
    assert!(parse_chat_completion(&json!({"choices":[]})).is_err());
}
