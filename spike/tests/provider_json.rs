use hybrid_spike::{openwebui_search_request, parse_chat_completion};

#[test]
fn native_search_request_carries_required_flow_fields() {
    let messages = vec![serde_json::json!({"role":"user", "content":"Search test"})];
    let request = openwebui_search_request(
        "nemotron-3-nano:30b",
        "chat-1",
        "assistant-1",
        "session-1",
        &messages,
    );
    assert_eq!(request["model"], "nemotron-3-nano:30b");
    assert_eq!(request["chat_id"], "chat-1");
    assert_eq!(request["id"], "assistant-1");
    assert_eq!(request["session_id"], "session-1");
    assert_eq!(request["stream"], true);
    assert_eq!(request["features"]["web_search"], true);
    assert_eq!(request["messages"], serde_json::json!(messages));
}

#[test]
fn parses_non_streaming_openai_chat_completion_content() {
    let response = serde_json::json!({
        "id": "chatcmpl-test",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": "OK"}, "finish_reason": "stop"}]
    });
    assert_eq!(parse_chat_completion(&response).unwrap(), "OK");
}

#[test]
fn rejects_completion_without_assistant_content() {
    let response = serde_json::json!({"choices": []});
    assert!(parse_chat_completion(&response).is_err());
}
