use conversation_model::{
    ContentBlock, GenerationRoute, GenerationState, MessageRole, SyncPolicy, TextAttachment,
};
use omarchy_owui_openwebui_protocol::{from_openwebui_chat, to_openwebui_chat, OpenWebUiError};
use serde_json::json;
use std::collections::HashMap;

fn remote_chat() -> serde_json::Value {
    json!({
        "id": "remote-chat-7",
        "chat": {
            "title": "Imported branch",
            "history": {
                "currentId": "remote-assistant-b",
                "messages": {
                    "remote-user": {
                        "id": "remote-user",
                        "parentId": null,
                        "childrenIds": ["remote-assistant-a", "remote-assistant-b"],
                        "role": "user",
                        "content": "Question",
                        "timestamp": 1_700_000_000_i64
                    },
                    "remote-assistant-a": {
                        "id": "remote-assistant-a",
                        "parentId": "remote-user",
                        "childrenIds": [],
                        "role": "assistant",
                        "content": "Answer A",
                        "timestamp": 1_700_000_001_i64,
                        "model": "model-a"
                    },
                    "remote-assistant-b": {
                        "id": "remote-assistant-b",
                        "parentId": "remote-user",
                        "childrenIds": [],
                        "role": "assistant",
                        "content": "Answer B",
                        "timestamp": 1_700_000_002_i64,
                        "model": "model-b",
                        "sources": [{"title":"Search result","url":"https://example.test/source"}],
                        "vendor_extension": "discard-this"
                    }
                }
            }
        }
    })
}

#[test]
fn imports_reasoning_from_an_inactive_assistant_branch() {
    let mut remote = remote_chat();
    remote["chat"]["history"]["messages"]["remote-assistant-a"]["output"] = json!([
        {
            "type":"reasoning",
            "id":"r_inactive",
            "status":"completed",
            "content":[{"type":"output_text", "text":"Inactive branch reasoning."}]
        },
        {
            "type":"message",
            "id":"msg_inactive",
            "status":"completed",
            "content":[{"type":"output_text", "text":"Answer A"}]
        }
    ]);

    let imported = from_openwebui_chat(&remote, "instance-1", None).unwrap();
    let inactive = imported
        .messages
        .iter()
        .find(|message| {
            message
                .remote_mappings
                .get("instance-1")
                .map(String::as_str)
                == Some("remote-assistant-a")
        })
        .unwrap();
    assert!(inactive.content_blocks.contains(&ContentBlock::Reasoning(
        "Inactive branch reasoning.".into()
    )));
    assert_ne!(imported.active_message_id, Some(inactive.id));
}

#[test]
fn imports_all_message_text_parts_in_order_and_rejects_divergent_projection() {
    let mut remote = remote_chat();
    {
        let answer = &mut remote["chat"]["history"]["messages"]["remote-assistant-b"];
        answer["content"] = json!("Hello world\nFinal answer");
        answer["sources"] = json!([]);
        answer["output"] = json!([
            {"type":"message", "content":[
                {"type":"output_text", "text":"Hello "},
                {"type":"output_text", "text":"world"}
            ]},
            {"type":"reasoning", "content":[
                {"type":"output_text", "text":"Private reasoning"}
            ]},
            {"type":"message", "content":[
                {"type":"output_text", "text":"Final answer"}
            ]}
        ]);
    }

    let imported = from_openwebui_chat(&remote, "instance-1", None).unwrap();
    let imported_answer = imported
        .messages
        .iter()
        .find(|message| message.remote_mappings["instance-1"] == "remote-assistant-b")
        .unwrap();
    assert_eq!(
        imported_answer.content_blocks,
        vec![
            ContentBlock::Text("Hello world".into()),
            ContentBlock::Reasoning("Private reasoning".into()),
            ContentBlock::Text("Final answer".into()),
        ]
    );

    remote["chat"]["history"]["messages"]["remote-assistant-b"]["content"] =
        json!("Hello world\nFinal answer plus unrepresented text");
    assert!(from_openwebui_chat(&remote, "instance-1", None).is_err());
}

#[test]
fn rejects_text_from_unsupported_message_output_part_types() {
    let mut remote = remote_chat();
    let answer = &mut remote["chat"]["history"]["messages"]["remote-assistant-b"];
    answer["content"] = json!("Legacy text");
    answer["sources"] = json!([]);
    answer["output"] = json!([
        {"type":"message", "content":[
            {"type":"vendor_text", "text":"Legacy text"}
        ]}
    ]);

    assert!(from_openwebui_chat(&remote, "instance-1", None).is_err());
}

#[test]
fn rejects_non_array_structured_output() {
    let mut remote = remote_chat();
    remote["chat"]["history"]["messages"]["remote-assistant-b"]["sources"] = json!([]);
    remote["chat"]["history"]["messages"]["remote-assistant-b"]["output"] =
        json!({"type":"message", "content":[]});

    assert!(from_openwebui_chat(&remote, "instance-1", None).is_err());
}

#[test]
fn rejects_malformed_structured_output_items() {
    for malformed_item in [json!("not-an-output-item"), json!({}), json!({"type": 7})] {
        let mut remote = remote_chat();
        let answer = &mut remote["chat"]["history"]["messages"]["remote-assistant-b"];
        answer["sources"] = json!([]);
        answer["output"] = json!([malformed_item]);

        assert!(from_openwebui_chat(&remote, "instance-1", None).is_err());
    }
}

#[test]
fn rejects_message_output_text_parts_without_string_text() {
    let mut remote = remote_chat();
    remote["chat"]["history"]["messages"]["remote-assistant-b"]["sources"] = json!([]);
    remote["chat"]["history"]["messages"]["remote-assistant-b"]["output"] = json!([
        {"type":"message", "content":[{"type":"output_text"}]}
    ]);

    assert!(from_openwebui_chat(&remote, "instance-1", None).is_err());
}

#[test]
fn rejects_malformed_message_output_parts() {
    for malformed_part in [json!("not-a-content-part"), json!({}), json!({"type": 7})] {
        let mut remote = remote_chat();
        let answer = &mut remote["chat"]["history"]["messages"]["remote-assistant-b"];
        answer["sources"] = json!([]);
        answer["output"] = json!([{"type":"message", "content":[malformed_part]}]);

        assert!(from_openwebui_chat(&remote, "instance-1", None).is_err());
    }
}

#[test]
fn reasoning_only_or_empty_message_output_falls_back_to_top_level_content() {
    let mut remote = remote_chat();
    let answer = &mut remote["chat"]["history"]["messages"]["remote-assistant-b"];
    answer["sources"] = json!([]);
    answer["output"] = json!([
        {"type":"reasoning", "content":[{"type":"output_text", "text":"Thinking"}]},
        {"type":"message", "content":[]}
    ]);

    let imported = from_openwebui_chat(&remote, "instance-1", None).unwrap();
    let imported_answer = imported
        .messages
        .iter()
        .find(|message| message.remote_mappings["instance-1"] == "remote-assistant-b")
        .unwrap();
    assert_eq!(
        imported_answer.content_blocks,
        vec![
            ContentBlock::Reasoning("Thinking".into()),
            ContentBlock::Text("Answer B".into()),
        ]
    );
}

#[test]
fn preserves_openwebui_separator_between_adjacent_message_items() {
    let mut remote = remote_chat();
    let answer = &mut remote["chat"]["history"]["messages"]["remote-assistant-b"];
    answer["sources"] = json!([]);
    answer["content"] = json!("First part\nSecond");
    answer["output"] = json!([
        {"type":"message", "content":[
            {"type":"output_text", "text":"First "},
            {"type":"output_text", "text":"part"}
        ]},
        {"type":"message", "content":[
            {"type":"output_text", "text":"Second"}
        ]}
    ]);

    let imported = from_openwebui_chat(&remote, "instance-1", None).unwrap();
    let remote_ids = imported
        .messages
        .iter()
        .map(|message| (message.id, message.remote_mappings["instance-1"].clone()))
        .collect::<HashMap<_, _>>();
    let exported = to_openwebui_chat(&imported, "test-model", &remote_ids).unwrap();
    assert_eq!(
        exported.pointer("/chat/history/messages/remote-assistant-b/content"),
        Some(&json!("First part\nSecond"))
    );
    let output_texts = exported
        .pointer("/chat/history/messages/remote-assistant-b/output")
        .and_then(serde_json::Value::as_array)
        .unwrap()
        .iter()
        .filter(|item| item["type"] == "message")
        .map(|item| {
            item["content"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|part| part["text"].as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>();
    assert_eq!(output_texts, vec!["First part\nSecond"]);
    assert_eq!(output_texts.join("\n"), "First part\nSecond");
}

#[test]
fn imports_complete_tree_with_stable_local_ids_and_active_tip() {
    let imported = from_openwebui_chat(&remote_chat(), "instance-1", None).unwrap();
    assert_eq!(imported.sync_policy, SyncPolicy::Synced);
    assert_eq!(imported.sync_instance_id.as_deref(), Some("instance-1"));
    let local_user = imported
        .messages
        .iter()
        .find(|message| {
            message
                .remote_mappings
                .get("instance-1")
                .map(String::as_str)
                == Some("remote-user")
        })
        .unwrap();
    let local_a = imported
        .messages
        .iter()
        .find(|message| {
            message
                .remote_mappings
                .get("instance-1")
                .map(String::as_str)
                == Some("remote-assistant-a")
        })
        .unwrap();
    let local_b = imported
        .messages
        .iter()
        .find(|message| {
            message
                .remote_mappings
                .get("instance-1")
                .map(String::as_str)
                == Some("remote-assistant-b")
        })
        .unwrap();

    assert_ne!(local_user.id.to_string(), "remote-user");
    assert_eq!(local_user.role, MessageRole::User);
    assert_eq!(
        local_user.content_blocks,
        vec![ContentBlock::Text("Question".into())]
    );
    assert_eq!(local_user.timestamp_ms, 1_700_000_000_000);
    assert_eq!(local_a.parent_id, Some(local_user.id));
    assert_eq!(local_b.parent_id, Some(local_user.id));
    assert_eq!(imported.active_message_id, Some(local_b.id));
    assert_eq!(imported.remote_mappings["instance-1"], "remote-chat-7");
    let extensions: serde_json::Value =
        serde_json::from_str(&local_b.metadata["openwebui.wire_extensions"]).unwrap();
    assert_eq!(extensions["sources"][0]["title"], "Search result");
    assert_eq!(extensions.get("vendor_extension"), None);
    let mappings = imported
        .messages
        .iter()
        .map(|message| (message.id, message.remote_mappings["instance-1"].clone()))
        .collect::<HashMap<_, _>>();
    let exported = to_openwebui_chat(&imported, "model", &mappings).unwrap();
    assert_eq!(
        exported.pointer("/chat/history/messages/remote-assistant-b/sources/0/title"),
        Some(&json!("Search result"))
    );
}

#[test]
fn imports_only_results_from_completed_search_web_calls_as_source_blocks() {
    let mut remote = remote_chat();
    let answer = &mut remote["chat"]["history"]["messages"]["remote-assistant-b"];
    answer["sources"] = json!([]);
    answer["output"] = json!([
        {"type":"function_call", "name":"search_web", "status":"completed", "call_id":"search-1"},
        {"type":"function_call", "name":"search_web", "status":"in_progress", "call_id":"search-2"},
        {"type":"function_call_output", "status":"completed", "call_id":"search-1", "output":[
            {"type":"text", "text":"{\"results\":[{\"title\":\"Release notes\",\"link\":\"https://example.test/release\",\"snippet\":\"Published today\"}]}"}
        ]},
        {"type":"function_call_output", "status":"completed", "call_id":"search-2", "output":"{\"results\":[{\"title\":\"Partial\",\"link\":\"https://example.test/partial\"}]}"}
    ]);

    let imported = from_openwebui_chat(&remote, "instance-1", None).unwrap();
    let answer = imported
        .messages
        .iter()
        .find(|message| {
            message
                .remote_mappings
                .get("instance-1")
                .map(String::as_str)
                == Some("remote-assistant-b")
        })
        .unwrap();

    assert!(answer
        .content_blocks
        .contains(&ContentBlock::Source(conversation_model::Source {
            title: "Release notes".into(),
            url: "https://example.test/release".into(),
            snippet: Some("Published today".into()),
        })));
    assert!(!answer.content_blocks.iter().any(|block| matches!(
        block,
        ContentBlock::Source(source) if source.url == "https://example.test/partial"
    )));
}

#[test]
fn reimport_preserves_local_text_attachments_without_duplicating_flattened_content() {
    let mut imported = from_openwebui_chat(&remote_chat(), "instance-1", None).unwrap();
    let user = imported
        .messages
        .iter_mut()
        .find(|message| message.role == MessageRole::User)
        .unwrap();
    user.content_blocks
        .push(ContentBlock::Attachment(TextAttachment {
            name: "notes.md".into(),
            media_type: "text/markdown".into(),
            contents: "# notes".into(),
        }));
    let user_id = user.id;
    let remote_ids = imported
        .messages
        .iter()
        .map(|message| (message.id, message.remote_mappings["instance-1"].clone()))
        .collect::<HashMap<_, _>>();
    let mut exported = to_openwebui_chat(&imported, "model", &remote_ids).unwrap();
    exported["id"] = json!("remote-chat-7");

    let reimported = from_openwebui_chat(&exported, "instance-1", Some(imported)).unwrap();
    let user = reimported
        .messages
        .iter()
        .find(|message| message.id == user_id)
        .unwrap();

    assert_eq!(
        user.content_blocks,
        vec![
            ContentBlock::Text("Question".into()),
            ContentBlock::Attachment(TextAttachment {
                name: "notes.md".into(),
                media_type: "text/markdown".into(),
                contents: "# notes".into(),
            }),
        ]
    );
}

#[test]
fn reimport_reuses_existing_local_message_ids_for_the_same_instance() {
    let mut imported = from_openwebui_chat(&remote_chat(), "instance-1", None).unwrap();
    imported.messages[0]
        .remote_mappings
        .insert("instance-2".into(), "other-instance-message".into());
    let reimported =
        from_openwebui_chat(&remote_chat(), "instance-1", Some(imported.clone())).unwrap();

    assert_eq!(reimported.id, imported.id);
    assert_eq!(reimported.messages.len(), imported.messages.len());
    for (before, after) in imported.messages.iter().zip(&reimported.messages) {
        assert_eq!(before.id, after.id);
    }
    assert_eq!(
        reimported.messages[0]
            .remote_mappings
            .get("instance-2")
            .map(String::as_str),
        Some("other-instance-message")
    );
}

#[test]
fn imports_generated_root_title_when_chat_payload_keeps_new_conversation_placeholder() {
    let mut remote = remote_chat();
    remote["title"] = json!("Generated title from Open WebUI");
    remote["chat"]["title"] = json!("New conversation");

    let imported = from_openwebui_chat(&remote, "instance-1", None).unwrap();

    assert_eq!(imported.title, "Generated title from Open WebUI");
}

#[test]
fn readback_preserves_local_provider_and_route_provenance_on_inactive_branches() {
    let mut imported = from_openwebui_chat(&remote_chat(), "instance-1", None).unwrap();
    let inactive = imported
        .messages
        .iter_mut()
        .find(|message| message.remote_mappings["instance-1"] == "remote-assistant-a")
        .unwrap();
    inactive.provider = Some("direct-provider-profile".into());
    inactive
        .metadata
        .insert("inference.route".into(), "direct".into());
    let id = inactive.id;
    let reimported = from_openwebui_chat(&remote_chat(), "instance-1", Some(imported)).unwrap();
    let inactive = reimported
        .messages
        .iter()
        .find(|message| message.id == id)
        .unwrap();

    assert_eq!(
        inactive.provider.as_deref(),
        Some("direct-provider-profile")
    );
    assert_eq!(inactive.metadata["inference.route"], "direct");
    assert_eq!(inactive.model.as_deref(), Some("model-a"));
}

#[test]
fn mapped_readback_preserves_running_generation_metadata() {
    let mut existing = from_openwebui_chat(&remote_chat(), "instance-1", None).unwrap();
    let placeholder = existing
        .messages
        .iter_mut()
        .find(|message| message.remote_mappings["instance-1"] == "remote-assistant-b")
        .unwrap();
    placeholder.set_generation_operation(
        GenerationRoute::OpenWebUi,
        GenerationState::Running,
        Some("boot-id|4242|123456"),
    );
    let placeholder_id = placeholder.id;
    let mut final_remote = remote_chat();
    final_remote["chat"]["history"]["messages"]["remote-assistant-b"]["done"] = json!(true);

    let reimported = from_openwebui_chat(&final_remote, "instance-1", Some(existing)).unwrap();
    let placeholder = reimported
        .messages
        .iter()
        .find(|message| message.id == placeholder_id)
        .unwrap();

    assert_eq!(
        placeholder.generation_route(),
        Some(GenerationRoute::OpenWebUi)
    );
    assert_eq!(
        placeholder.generation_state(),
        Some(GenerationState::Running)
    );
    assert_eq!(placeholder.generation_owner(), Some("boot-id|4242|123456"));
}

#[test]
fn readback_preserves_local_user_model_when_wire_omits_it() {
    let mut imported = from_openwebui_chat(&remote_chat(), "instance-1", None).unwrap();
    let user = imported
        .messages
        .iter_mut()
        .find(|message| message.role == MessageRole::User)
        .unwrap();
    user.model = Some("direct-turn-model".into());
    let id = user.id;
    let reimported = from_openwebui_chat(&remote_chat(), "instance-1", Some(imported)).unwrap();
    assert_eq!(
        reimported
            .messages
            .iter()
            .find(|message| message.id == id)
            .unwrap()
            .model
            .as_deref(),
        Some("direct-turn-model")
    );
}

#[test]
fn readback_keeps_user_model_when_server_adds_a_different_model() {
    let mut remote = remote_chat();
    let mut imported = from_openwebui_chat(&remote, "instance-1", None).unwrap();
    let user = imported
        .messages
        .iter_mut()
        .find(|message| message.role == MessageRole::User)
        .unwrap();
    user.model = Some("direct-turn-model".into());
    let id = user.id;
    remote["chat"]["history"]["messages"]["remote-user"]["model"] = json!("server-added-model");
    let reimported = from_openwebui_chat(&remote, "instance-1", Some(imported)).unwrap();
    assert_eq!(
        reimported
            .messages
            .iter()
            .find(|message| message.id == id)
            .unwrap()
            .model
            .as_deref(),
        Some("direct-turn-model")
    );
}

#[test]
fn imports_openwebui_structured_reasoning_output_as_a_separate_content_block() {
    let mut remote = remote_chat();
    let assistant = &mut remote["chat"]["history"]["messages"]["remote-assistant-b"];
    assistant["output"] = json!([
        {
            "type":"reasoning",
            "id":"r_test",
            "status":"completed",
            "content":[{"type":"output_text", "text":"Check the premises."}]
        },
        {
            "type":"message",
            "id":"msg_test",
            "status":"completed",
            "content":[{"type":"output_text", "text":"Answer B"}]
        }
    ]);

    let imported = from_openwebui_chat(&remote, "instance-1", None).unwrap();
    let assistant = imported
        .messages
        .iter()
        .find(|message| {
            message
                .remote_mappings
                .get("instance-1")
                .map(String::as_str)
                == Some("remote-assistant-b")
        })
        .unwrap();
    assert!(assistant
        .content_blocks
        .contains(&ContentBlock::Reasoning("Check the premises.".to_owned())));
    assert!(assistant
        .content_blocks
        .contains(&ContentBlock::Text("Answer B".to_owned())));
}

#[test]
fn imports_interleaved_reasoning_and_message_output_in_wire_order() {
    let mut remote = remote_chat();
    let assistant = &mut remote["chat"]["history"]["messages"]["remote-assistant-b"];
    assistant["content"] = json!("Before\nAfter");
    assistant["output"] = json!([
        {"type":"message", "content":[{"type":"output_text", "text":"Before"}]},
        {"type":"reasoning", "content":[{"type":"output_text", "text":"Middle thought"}]},
        {"type":"message", "content":[{"type":"output_text", "text":"After"}]}
    ]);

    let imported = from_openwebui_chat(&remote, "instance-1", None).unwrap();
    let assistant = imported
        .messages
        .iter()
        .find(|message| {
            message
                .remote_mappings
                .get("instance-1")
                .map(String::as_str)
                == Some("remote-assistant-b")
        })
        .unwrap();
    assert_eq!(
        &assistant.content_blocks[..3],
        &[
            ContentBlock::Text("Before".into()),
            ContentBlock::Reasoning("Middle thought".into()),
            ContentBlock::Text("After".into()),
        ]
    );
}

#[test]
fn import_rejects_missing_parent_instead_of_flattening_the_tree() {
    let mut remote = remote_chat();
    remote["chat"]["history"]["messages"]["remote-assistant-a"]["parentId"] =
        json!("missing-parent");

    assert!(from_openwebui_chat(&remote, "instance-1", None).is_err());
}

#[test]
fn reimport_reports_remote_message_deletion_without_dropping_local_data() {
    let imported = from_openwebui_chat(&remote_chat(), "instance-1", None).unwrap();
    let mut remote = remote_chat();
    remote["chat"]["history"]["messages"]
        .as_object_mut()
        .unwrap()
        .remove("remote-assistant-a");
    remote["chat"]["history"]["currentId"] = json!("remote-assistant-b");

    let error = from_openwebui_chat(&remote, "instance-1", Some(imported)).unwrap_err();

    assert!(
        matches!(error, OpenWebUiError::RemoteMessageMissing(id) if id == "remote-assistant-a")
    );
}

#[test]
fn exporting_an_imported_incomplete_assistant_does_not_mark_it_done() {
    let mut remote = remote_chat();
    remote["chat"]["history"]["messages"]["remote-assistant-a"]["done"] = json!(false);
    let imported = from_openwebui_chat(&remote, "instance-1", None).unwrap();
    let mappings = imported
        .messages
        .iter()
        .map(|message| (message.id, message.remote_mappings["instance-1"].clone()))
        .collect();
    let exported = to_openwebui_chat(&imported, "model", &mappings).unwrap();
    assert_eq!(
        exported["chat"]["history"]["messages"]["remote-assistant-a"]["done"],
        false
    );
}
