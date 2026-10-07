use conversation_model::{ContentBlock, Conversation, MessageRole, Source, TextAttachment};
use omarchy_owui_openwebui_protocol::{
    preserve_openwebui_chat_metadata, to_openwebui_chat, validate_openwebui_chat_readback,
    OpenWebUiError,
};
use serde_json::{json, Value};
use std::collections::HashMap;

fn fixture() -> (Value, Value) {
    let mut conversation = Conversation::new("Readback fixture");
    let user = conversation
        .append_message(
            None,
            MessageRole::User,
            vec![
                ContentBlock::Text("Question".into()),
                ContentBlock::Attachment(TextAttachment {
                    name: "notes.md".into(),
                    media_type: "text/markdown".into(),
                    contents: "Evidence".into(),
                }),
            ],
            None,
            None,
        )
        .unwrap();
    let first = conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Inactive answer".into())],
            None,
            Some("model".into()),
        )
        .unwrap();
    let active = conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![
                ContentBlock::Text("Active answer".into()),
                ContentBlock::Source(Source {
                    title: "Reference".into(),
                    url: "https://example.test".into(),
                    snippet: Some("Evidence".into()),
                }),
            ],
            None,
            Some("model".into()),
        )
        .unwrap();
    let payload = to_openwebui_chat(
        &conversation,
        "model",
        &HashMap::from([
            (user, "user".into()),
            (first, "inactive".into()),
            (active, "active".into()),
        ]),
    )
    .unwrap();
    let mut remote = json!({"id": "chat", "chat": payload["chat"], "meta": {"tags": ["keep"]},
        "pinned": true, "folder_id": "folder", "archived": true, "share_id": "share", "updated_at": 1});
    remote["chat"]["params"] = json!({"temperature": 0.3});
    remote["chat"]["history"]["messages"]["inactive"]["output"] =
        json!([{"type":"status", "value":"retained"}]);
    let mut payload = payload;
    preserve_openwebui_chat_metadata(&mut payload, &remote).unwrap();
    (payload, remote)
}

#[test]
fn validates_content_tree_attachments_sources_and_opaque_metadata() {
    let (payload, remote) = fixture();
    validate_openwebui_chat_readback(&payload, "chat", &remote, Some(&remote)).unwrap();
    validate_openwebui_chat_readback(&payload, "chat", &remote, None).unwrap();
}

#[test]
fn mapped_overlay_uses_target_instance_opaque_fields_not_another_instances_import() {
    let (mut payload, mut instance_a) = fixture();
    let mut instance_b = instance_a.clone();
    instance_a["chat"]["history"]["messages"]["inactive"]["output"] =
        json!([{"type":"status", "value":"A"}]);
    instance_b["chat"]["history"]["messages"]["inactive"]["output"] =
        json!([{"type":"status", "value":"B"}]);
    payload["chat"]["history"]["messages"]["inactive"]["output"] =
        instance_b["chat"]["history"]["messages"]["inactive"]["output"].clone();
    preserve_openwebui_chat_metadata(&mut payload, &instance_a).unwrap();
    assert_eq!(
        payload["chat"]["history"]["messages"]["inactive"]["output"],
        instance_a["chat"]["history"]["messages"]["inactive"]["output"]
    );
}

#[test]
fn rejects_structured_message_output_that_disagrees_with_top_level_content() {
    let (mut payload, mut remote) = fixture();
    remote["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "content":[{"type":"output_text", "text":"Different answer"}]}
    ]);
    preserve_openwebui_chat_metadata(&mut payload, &remote).unwrap();

    assert!(matches!(
        validate_openwebui_chat_readback(&payload, "chat", &remote, Some(&remote)),
        Err(OpenWebUiError::ChatReadbackMismatch)
    ));
}

#[test]
fn mapped_overlay_merges_every_output_text_part_by_position() {
    let (mut payload, mut base) = fixture();
    base["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"reasoning", "id":"reasoning-old", "status":"completed", "content":[
            {"type":"output_text", "text":"Old first"},
            {"type":"output_text", "text":"Old second"}
        ]}
    ]);
    payload["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"reasoning", "id":"reasoning-new", "status":"completed", "content":[
            {"type":"output_text", "text":"New first"},
            {"type":"output_text", "text":"New second"}
        ]}
    ]);

    preserve_openwebui_chat_metadata(&mut payload, &base).unwrap();
    let content = payload["chat"]["history"]["messages"]["active"]["output"][0]["content"]
        .as_array()
        .unwrap();
    assert_eq!(content[0]["text"], "New first");
    assert_eq!(content[1]["text"], "New second");
}

#[test]
fn mapped_overlay_keeps_interleaved_output_order_and_target_tools() {
    let (mut payload, mut base) = fixture();
    base["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"function_call", "call_id":"tool-before"},
        {"type":"message", "id":"old-message", "content":[{"type":"output_text", "text":"Old"}]},
        {"type":"function_call_output", "call_id":"tool-after", "output":"kept"},
        {"type":"reasoning", "id":"old-reasoning", "content":[{"type":"output_text", "text":"Old thought"}]}
    ]);
    payload["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "id":"new-message-0", "content":[{"type":"output_text", "text":"Before"}]},
        {"type":"reasoning", "id":"new-reasoning", "content":[{"type":"output_text", "text":"Thought"}]},
        {"type":"message", "id":"new-message-1", "content":[{"type":"output_text", "text":"After"}]}
    ]);

    preserve_openwebui_chat_metadata(&mut payload, &base).unwrap();
    let output = payload["chat"]["history"]["messages"]["active"]["output"]
        .as_array()
        .unwrap();
    assert_eq!(output[0]["call_id"], "tool-before");
    assert_eq!(output[1]["content"][0]["text"], "Before");
    assert_eq!(output[2]["content"][0]["text"], "Thought");
    assert_eq!(output[3]["content"][0]["text"], "After");
    assert_eq!(output[4]["call_id"], "tool-after");
}

#[test]
fn mapped_overlay_rejects_ambiguous_segment_changes_with_opaque_fields() {
    let (mut payload, mut base) = fixture();
    base["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "id":"old-message-0", "vendor_segment":"first",
         "content":[{"type":"output_text", "text":"First old"}]},
        {"type":"message", "id":"old-message-1", "vendor_segment":"second",
         "content":[{"type":"output_text", "text":"Second old"}]}
    ]);
    payload["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "id":"new-message-0", "content":[{"type":"output_text", "text":"Inserted"}]},
        {"type":"message", "id":"new-message-1", "content":[{"type":"output_text", "text":"First new"}]},
        {"type":"message", "id":"new-message-2", "content":[{"type":"output_text", "text":"Second new"}]}
    ]);

    assert!(preserve_openwebui_chat_metadata(&mut payload, &base).is_err());
}

#[test]
fn mapped_overlay_matches_opaque_fields_to_unique_unchanged_segments() {
    let (mut payload, mut base) = fixture();
    base["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "id":"old-message-0", "vendor_segment":"first",
         "content":[{"type":"output_text", "text":"First"}]},
        {"type":"message", "id":"old-message-1", "vendor_segment":"second",
         "content":[{"type":"output_text", "text":"Second"}]}
    ]);
    payload["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "id":"new-message-0", "content":[{"type":"output_text", "text":"Inserted"}]},
        {"type":"message", "id":"new-message-1", "content":[{"type":"output_text", "text":"First"}]},
        {"type":"message", "id":"new-message-2", "content":[{"type":"output_text", "text":"Second"}]}
    ]);

    preserve_openwebui_chat_metadata(&mut payload, &base).unwrap();
    let output = payload["chat"]["history"]["messages"]["active"]["output"]
        .as_array()
        .unwrap();
    assert_eq!(output[0]["content"][0]["text"], "Inserted");
    assert!(output[0].get("vendor_segment").is_none());
    assert_eq!(output[1]["vendor_segment"], "first");
    assert_eq!(output[2]["vendor_segment"], "second");
}

#[test]
fn mapped_overlay_rejects_duplicate_segments_with_ambiguous_opaque_identity() {
    let (mut payload, mut base) = fixture();
    base["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "id":"old-message-0", "vendor_segment":"first",
         "content":[{"type":"output_text", "text":"Repeated"}]},
        {"type":"message", "id":"old-message-1", "vendor_segment":"second",
         "content":[{"type":"output_text", "text":"Repeated"}]}
    ]);
    payload["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "id":"new-message-0", "content":[{"type":"output_text", "text":"Repeated"}]},
        {"type":"message", "id":"new-message-1", "content":[{"type":"output_text", "text":"Repeated"}]}
    ]);

    assert!(preserve_openwebui_chat_metadata(&mut payload, &base).is_err());
}

#[test]
fn mapped_overlay_rejects_ambiguous_signatures_across_different_part_segmentations() {
    let (mut payload, mut base) = fixture();
    base["chat"]["history"]["messages"]["active"]["content"] = json!("abc\nabc");
    base["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "id":"old-message-0", "vendor_segment":"first",
         "content":[{"type":"output_text", "text":"ab"}, {"type":"output_text", "text":"c"}]},
        {"type":"message", "id":"old-message-1", "vendor_segment":"second",
         "content":[{"type":"output_text", "text":"a"}, {"type":"output_text", "text":"bc"}]}
    ]);
    payload["chat"]["history"]["messages"]["active"]["content"] = json!("abc\nabc");
    payload["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "id":"new-message-0",
         "content":[{"type":"output_text", "text":"a"}, {"type":"output_text", "text":"bc"}]},
        {"type":"message", "id":"new-message-1",
         "content":[{"type":"output_text", "text":"ab"}, {"type":"output_text", "text":"c"}]}
    ]);

    assert!(preserve_openwebui_chat_metadata(&mut payload, &base).is_err());
}

#[test]
fn mapped_overlay_rejects_same_count_changed_segments_with_opaque_metadata() {
    let (mut payload, mut base) = fixture();
    base["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "id":"old-message-0", "vendor_segment":"first",
         "content":[{"type":"output_text", "text":"First old"}]},
        {"type":"message", "id":"old-message-1", "vendor_segment":"second",
         "content":[{"type":"output_text", "text":"Second old"}]}
    ]);
    payload["chat"]["history"]["messages"]["active"]["content"] = json!("First new\nSecond new");
    payload["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "id":"new-message-0", "content":[{"type":"output_text", "text":"First new"}]},
        {"type":"message", "id":"new-message-1", "content":[{"type":"output_text", "text":"Second new"}]}
    ]);

    assert!(preserve_openwebui_chat_metadata(&mut payload, &base).is_err());
}

#[test]
fn mapped_overlay_rejects_reordered_text_parts_with_opaque_part_metadata() {
    let (mut payload, mut base) = fixture();
    base["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "id":"stable-message", "content":[
            {"type":"output_text", "text":"Alpha", "vendor_part":"first"},
            {"type":"output_text", "text":"Beta", "vendor_part":"second"}
        ]}
    ]);
    payload["chat"]["history"]["messages"]["active"]["content"] = json!("BetaAlpha");
    payload["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"message", "id":"stable-message", "content":[
            {"type":"output_text", "text":"Beta"},
            {"type":"output_text", "text":"Alpha"}
        ]}
    ]);

    assert!(preserve_openwebui_chat_metadata(&mut payload, &base).is_err());
}

#[test]
fn mapped_overlay_rejects_stale_text_bearing_extension_parts() {
    let (mut payload, mut base) = fixture();
    base["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"reasoning", "id":"reasoning-old", "content":[
            {"type":"output_text", "text":"Old"},
            {"type":"vendor_text", "text":"stale projection"}
        ]}
    ]);
    payload["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"reasoning", "id":"reasoning-new", "content":[
            {"type":"output_text", "text":"New"}
        ]}
    ]);

    assert!(preserve_openwebui_chat_metadata(&mut payload, &base).is_err());
}

#[test]
fn mapped_overlay_replaces_reasoning_but_retains_target_instance_tool_output() {
    let (mut payload, mut base) = fixture();
    base["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"function_call", "name":"search_web", "call_id":"tool-a", "status":"completed"},
        {"type":"reasoning", "id":"old-reasoning", "status":"completed",
         "reasoning_details":[{"type":"vendor_reasoning", "value":"retain"}],
         "content":[{"type":"output_text", "text":"Old thought", "vendor_annotation":"retain"}]}
    ]);
    payload["chat"]["history"]["messages"]["active"]["output"] = json!([
        {"type":"reasoning", "id":"new-reasoning", "status":"completed",
         "content":[{"type":"output_text", "text":"New thought"}]},
        {"type":"message", "id":"new-message", "status":"completed",
         "content":[{"type":"output_text", "text":"Active answer"}]}
    ]);

    preserve_openwebui_chat_metadata(&mut payload, &base).unwrap();
    let output = payload["chat"]["history"]["messages"]["active"]["output"]
        .as_array()
        .unwrap();
    assert!(output.iter().any(|item| item["call_id"] == "tool-a"));
    assert!(output
        .iter()
        .any(|item| item.pointer("/content/0/text") == Some(&json!("New thought"))));
    assert!(!output
        .iter()
        .any(|item| item.pointer("/content/0/text") == Some(&json!("Old thought"))));
    let reasoning = output
        .iter()
        .find(|item| item["type"] == "reasoning")
        .unwrap();
    assert_eq!(reasoning["id"], "old-reasoning");
    assert_eq!(reasoning["reasoning_details"][0]["value"], "retain");
    assert_eq!(reasoning["content"][0]["vendor_annotation"], "retain");
}

#[test]
fn validates_explicit_nested_title_not_just_the_effective_root_title() {
    let (payload, base) = fixture();
    let mut readback = base.clone();
    readback["title"] = payload["chat"]["title"].clone();
    readback["chat"]["title"] = json!("Unexpected nested rewrite");
    assert!(validate_openwebui_chat_readback(&payload, "chat", &readback, Some(&base)).is_err());

    readback["chat"].as_object_mut().unwrap().remove("title");
    assert!(validate_openwebui_chat_readback(&payload, "chat", &readback, Some(&base)).is_err());
    readback["chat"]["title"] = Value::Null;
    assert!(validate_openwebui_chat_readback(&payload, "chat", &readback, Some(&base)).is_err());
}

#[test]
fn rejects_server_added_model_that_would_overwrite_local_user_provenance() {
    let (mut payload, base) = fixture();
    payload["chat"]["history"]["messages"]["user"]["model"] = json!("direct-user-model");
    let mut readback = base.clone();
    readback["chat"]["history"]["messages"]["user"]["model"] = json!("server-added-model");
    assert!(validate_openwebui_chat_readback(&payload, "chat", &readback, Some(&base)).is_err());
}

#[test]
fn rejects_same_identity_rewrites_and_metadata_loss() {
    let (payload, base) = fixture();
    let mutations = [
        ("/id", json!("wrong-chat")),
        ("/chat/title", json!("Unexpected rename")),
        ("/chat/models", json!([])),
        ("/chat/params/temperature", json!(0.9)),
        ("/chat/history/currentId", json!("inactive")),
        (
            "/chat/history/messages/inactive/content",
            json!("Changed inactive answer"),
        ),
        ("/chat/history/messages/active/parentId", Value::Null),
        ("/chat/history/messages/user/childrenIds", json!(["active"])),
        (
            "/chat/history/messages/user/content",
            json!("Question without attachment"),
        ),
        ("/chat/history/messages/active/role", json!("user")),
        (
            "/chat/history/messages/active/model",
            json!("another-model"),
        ),
        ("/chat/history/messages/active/timestamp", json!(0)),
        ("/chat/history/messages/active/done", json!(false)),
        ("/chat/history/messages/active/sources", json!([])),
        ("/chat/history/messages/inactive/output", json!([])),
        ("/meta/tags", json!([])),
        ("/pinned", json!(false)),
        ("/folder_id", Value::Null),
        ("/archived", json!(false)),
        ("/share_id", Value::Null),
    ];
    for (path, value) in mutations {
        let mut remote = base.clone();
        *remote.pointer_mut(path).unwrap() = value;
        assert!(
            matches!(
                validate_openwebui_chat_readback(&payload, "chat", &remote, Some(&base)),
                Err(OpenWebUiError::ChatReadbackMismatch)
            ),
            "mutation {path} must conflict"
        );
    }
    for key in ["meta", "pinned", "folder_id", "archived", "share_id"] {
        let mut remote = base.clone();
        remote.as_object_mut().unwrap().remove(key);
        assert!(
            validate_openwebui_chat_readback(&payload, "chat", &remote, Some(&base)).is_err(),
            "missing {key}"
        );
    }
    let mut remote = base.clone();
    remote["chat"]["history"]["messages"]["extra"] = json!({"id": "extra"});
    assert!(validate_openwebui_chat_readback(&payload, "chat", &remote, Some(&base)).is_err());
}

#[test]
fn permits_documented_observation_changes_and_child_order_but_not_duplicate_links() {
    let (payload, base) = fixture();
    let mut remote = base.clone();
    remote["updated_at"] = json!(2);
    remote["chat"]["history"]["messages"]["active"]["server_added"] = json!(true);
    remote["chat"]["history"]["messages"]["user"]["childrenIds"] = json!(["active", "inactive"]);
    validate_openwebui_chat_readback(&payload, "chat", &remote, Some(&base)).unwrap();
    remote["chat"]["history"]["messages"]["user"]["childrenIds"] =
        json!(["active", "inactive", "active"]);
    assert!(validate_openwebui_chat_readback(&payload, "chat", &remote, Some(&base)).is_err());
}

#[test]
fn only_placeholder_titles_allow_server_generated_title_normalization() {
    let (mut payload, mut remote) = fixture();
    payload["chat"]["title"] = json!("New conversation");
    remote["chat"]["title"] = json!("New conversation");
    remote["title"] = json!("Generated title");
    validate_openwebui_chat_readback(&payload, "chat", &remote, None).unwrap();
    payload["chat"]["title"] = json!("Explicit local title");
    assert!(validate_openwebui_chat_readback(&payload, "chat", &remote, None).is_err());
}

#[test]
fn rejects_a_server_active_tip_that_disagrees_with_history() {
    let (payload, mut remote) = fixture();
    remote["current_message_id"] = json!("inactive");
    assert!(validate_openwebui_chat_readback(&payload, "chat", &remote, None).is_err());
}
