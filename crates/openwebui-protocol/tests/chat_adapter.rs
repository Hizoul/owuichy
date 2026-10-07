use conversation_model::{
    ContentBlock, Conversation, GenerationRoute, GenerationState, MessageId, MessageRole,
    TextAttachment,
};
use omarchy_owui_openwebui_protocol::to_openwebui_chat;
use std::collections::HashMap;

#[test]
fn exports_running_generation_as_incomplete() {
    let mut conversation = Conversation::new("Running generation fixture");
    let user = conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let assistant = conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("partial".into())],
            Some("openai-compatible".into()),
            Some("test-model".into()),
        )
        .unwrap();
    conversation
        .messages
        .iter_mut()
        .find(|message| message.id == assistant)
        .unwrap()
        .set_generation_operation(
            GenerationRoute::Direct,
            GenerationState::Running,
            Some("owner"),
        );

    let chat = to_openwebui_chat(&conversation, "test-model", &HashMap::new()).unwrap();

    assert_eq!(
        chat["chat"]["history"]["messages"][assistant.to_string()]["done"],
        false
    );
}

#[test]
fn exports_text_attachments_as_named_content_for_openwebui() {
    let mut conversation = Conversation::new("Attachment fixture");
    let user = conversation
        .append_message(
            None,
            MessageRole::User,
            vec![
                ContentBlock::Text("Summarize".into()),
                ContentBlock::Attachment(TextAttachment {
                    name: "notes.md".into(),
                    media_type: "text/markdown".into(),
                    contents: "# details".into(),
                }),
            ],
            None,
            None,
        )
        .unwrap();

    let chat = to_openwebui_chat(
        &conversation,
        "test-model",
        &HashMap::from([(user, "remote-user".to_owned())]),
    )
    .unwrap();

    assert_eq!(
        chat["chat"]["history"]["messages"]["remote-user"]["content"],
        "Summarize\n\n[Attachment: notes.md]\n# details"
    );
}

#[test]
fn exports_full_message_tree_with_active_branch_and_remote_ids() {
    let mut conversation = Conversation::new("Tree fixture");
    let user = conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let alternate = conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Other answer".into())],
            None,
            Some("test-model".into()),
        )
        .unwrap();
    let active = conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Selected answer".into())],
            None,
            Some("test-model".into()),
        )
        .unwrap();
    conversation
        .messages
        .iter_mut()
        .find(|message| message.id == user)
        .unwrap()
        .timestamp_ms = 1_700_000_000_123;
    let remote_ids = HashMap::from([
        (user, "remote-user".to_owned()),
        (alternate, "remote-alternate".to_owned()),
        (active, "remote-active".to_owned()),
    ]);

    let chat = to_openwebui_chat(&conversation, "test-model", &remote_ids).unwrap();
    let history = &chat["chat"]["history"];

    assert_eq!(history["currentId"], "remote-active");
    assert_eq!(
        history["messages"]["remote-user"]["childrenIds"],
        serde_json::json!(["remote-alternate", "remote-active"])
    );
    assert_eq!(
        history["messages"]["remote-active"]["parentId"],
        "remote-user"
    );
    assert_eq!(
        history["messages"]["remote-active"]["content"],
        "Selected answer"
    );
    assert_eq!(
        history["messages"]["remote-user"]["timestamp"],
        1_700_000_000_i64
    );
    assert_eq!(chat["chat"]["messages"].as_array().unwrap().len(), 3);
    assert!(history["messages"].get(user.to_string()).is_none());
}

#[test]
fn exports_reasoning_in_the_versioned_openwebui_output_representation() {
    let mut conversation = Conversation::new("Reasoning fixture");
    let user = conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let assistant = conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![
                ContentBlock::Reasoning("Check the premises.".into()),
                ContentBlock::Text("Answer".into()),
            ],
            None,
            Some("test-model".into()),
        )
        .unwrap();
    let remote_ids = HashMap::from([
        (user, "remote-user".to_owned()),
        (assistant, "remote-assistant".to_owned()),
    ]);

    let exported = to_openwebui_chat(&conversation, "test-model", &remote_ids).unwrap();
    let output = exported
        .pointer("/chat/history/messages/remote-assistant/output")
        .unwrap();
    assert_eq!(output[0]["type"], "reasoning");
    assert_eq!(output[0]["status"], "completed");
    assert_eq!(output[0]["content"][0]["type"], "output_text");
    assert_eq!(output[0]["content"][0]["text"], "Check the premises.");
    assert_eq!(output[1]["type"], "message");
    assert_eq!(output[1]["content"][0]["text"], "Answer");
    assert_eq!(
        exported.pointer("/chat/history/messages/remote-assistant/content"),
        Some(&serde_json::json!("Answer"))
    );
}

#[test]
fn export_preserves_interleaved_reasoning_and_message_segments() {
    let mut conversation = Conversation::new("Interleaved fixture");
    let user = conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let assistant = conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![
                ContentBlock::Text("Before".into()),
                ContentBlock::Reasoning("Middle thought".into()),
                ContentBlock::Text("After".into()),
            ],
            None,
            Some("test-model".into()),
        )
        .unwrap();

    let exported = to_openwebui_chat(
        &conversation,
        "test-model",
        &HashMap::from([
            (user, "remote-user".to_owned()),
            (assistant, "remote-assistant".to_owned()),
        ]),
    )
    .unwrap();
    let message = &exported["chat"]["history"]["messages"]["remote-assistant"];
    assert_eq!(message["content"], "Before\nAfter");
    assert_eq!(message["output"][0]["type"], "message");
    assert_eq!(message["output"][0]["content"][0]["text"], "Before");
    assert_eq!(message["output"][1]["type"], "reasoning");
    assert_eq!(message["output"][1]["content"][0]["text"], "Middle thought");
    assert_eq!(message["output"][2]["type"], "message");
    assert_eq!(message["output"][2]["content"][0]["text"], "After");
}

#[test]
fn exports_incomplete_reasoning_with_an_in_progress_output_status() {
    let mut conversation = Conversation::new("Partial reasoning fixture");
    let user = conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let assistant = conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Reasoning("Partial thought".into())],
            None,
            Some("test-model".into()),
        )
        .unwrap();
    conversation
        .messages
        .iter_mut()
        .find(|message| message.id == assistant)
        .unwrap()
        .metadata
        .insert("openwebui.incomplete".into(), "true".into());
    let remote_ids = HashMap::from([
        (user, "remote-user".to_owned()),
        (assistant, "remote-assistant".to_owned()),
    ]);

    let exported = to_openwebui_chat(&conversation, "test-model", &remote_ids).unwrap();
    let output = &exported["chat"]["history"]["messages"]["remote-assistant"]["output"];
    assert_eq!(output[0]["status"], "in_progress");
    assert_eq!(output[1]["status"], "in_progress");
    assert_eq!(
        exported["chat"]["history"]["messages"]["remote-assistant"]["done"],
        false
    );
}

#[test]
fn export_rejects_an_active_message_missing_from_the_tree() {
    let mut conversation = Conversation::new("Invalid fixture");
    conversation.active_message_id = Some(MessageId(uuid::Uuid::new_v4()));

    assert!(to_openwebui_chat(&conversation, "model", &HashMap::new()).is_err());
}
