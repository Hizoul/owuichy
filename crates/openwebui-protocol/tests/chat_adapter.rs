use conversation_model::{ContentBlock, Conversation, MessageId, MessageRole, TextAttachment};
use omarchy_owui_openwebui_protocol::to_openwebui_chat;
use std::collections::HashMap;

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
fn export_rejects_an_active_message_missing_from_the_tree() {
    let mut conversation = Conversation::new("Invalid fixture");
    conversation.active_message_id = Some(MessageId(uuid::Uuid::new_v4()));

    assert!(to_openwebui_chat(&conversation, "model", &HashMap::new()).is_err());
}
