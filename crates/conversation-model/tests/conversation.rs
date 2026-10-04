use conversation_model::{
    ContentBlock, Conversation, MessageId, MessageRole, ModelError, SyncPolicy,
};
use uuid::Uuid;

#[test]
fn new_conversation_has_local_identity_and_empty_history() {
    let conversation = Conversation::new("Untitled");

    assert!(Uuid::parse_str(&conversation.id.to_string()).is_ok());
    assert_eq!(conversation.title, "Untitled");
    assert!(conversation.messages.is_empty());
    assert!(conversation.active_message_id.is_none());
    assert!(conversation.updated_at_ms >= conversation.created_at_ms);
}

#[test]
fn new_conversation_defaults_to_local_only_and_no_remote_instance() {
    let conversation = Conversation::new("Private by default");

    assert_eq!(conversation.sync_policy, SyncPolicy::LocalOnly);
    assert_eq!(conversation.sync_instance_id, None);
}

#[test]
fn source_content_block_roundtrips_as_structured_data() {
    let source = ContentBlock::Source(conversation_model::Source {
        title: "Rust release notes".into(),
        url: "https://example.test/releases".into(),
        snippet: Some("Release details".into()),
    });

    let wire = serde_json::to_value(&source).unwrap();
    assert_eq!(wire["type"], "source");
    assert_eq!(wire["value"]["title"], "Rust release notes");
    assert_eq!(wire["value"]["url"], "https://example.test/releases");
    assert_eq!(
        serde_json::from_value::<ContentBlock>(wire).unwrap(),
        source
    );
}

#[test]
fn appending_messages_preserves_branches_and_active_leaf() {
    let mut conversation = Conversation::new("Branched");
    let user = conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let first_answer = conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("First".into())],
            Some("openai-compatible".into()),
            Some("model-a".into()),
        )
        .unwrap();
    let second_answer = conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Second".into())],
            Some("openai-compatible".into()),
            Some("model-b".into()),
        )
        .unwrap();

    assert_ne!(first_answer, second_answer);
    assert_eq!(conversation.messages.len(), 3);
    assert_eq!(conversation.messages[1].parent_id, Some(user));
    assert_eq!(conversation.messages[2].parent_id, Some(user));
    assert_eq!(conversation.active_message_id, Some(second_answer));
}

#[test]
fn append_rejects_unknown_parent() {
    let mut conversation = Conversation::new("Detached");
    let missing_parent = MessageId(Uuid::new_v4());

    let error = conversation
        .append_message(
            Some(missing_parent),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Orphan".into())],
            None,
            None,
        )
        .unwrap_err();

    assert_eq!(error, ModelError::UnknownParent(missing_parent));
}
