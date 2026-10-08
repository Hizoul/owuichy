use conversation_model::{
    ContentBlock, Conversation, MessageId, MessageRole, ModelError, SyncPolicy, TextAttachment,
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
fn selecting_an_alternative_response_switches_to_its_deepest_descendant() {
    let mut conversation = Conversation::new("response branches");
    let user = conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let first_response = conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("First answer".into())],
            None,
            None,
        )
        .unwrap();
    let follow_up = conversation
        .append_message(
            Some(first_response),
            MessageRole::User,
            vec![ContentBlock::Text("Follow-up".into())],
            None,
            None,
        )
        .unwrap();
    let first_branch_leaf = conversation
        .append_message(
            Some(follow_up),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Follow-up answer".into())],
            None,
            None,
        )
        .unwrap();
    let second_response = conversation
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Alternative answer".into())],
            None,
            None,
        )
        .unwrap();

    assert_eq!(conversation.branch_navigation_state().unwrap().current, 2);
    let previous = conversation.step_active_branch(-1).unwrap();
    assert_eq!(previous.current, 1);
    assert_eq!(conversation.active_message_id, Some(first_branch_leaf));

    let next = conversation.step_active_branch(1).unwrap();
    assert_eq!(next.current, 2);
    assert_eq!(conversation.active_message_id, Some(second_response));
    assert_eq!(conversation.messages.len(), 5);
}

#[test]
fn branch_navigation_targets_a_focused_fork_instead_of_the_active_tip() {
    let mut conversation = Conversation::new("focused branch");
    let user = conversation
        .append_message(None, MessageRole::User, vec![], None, None)
        .unwrap();
    let first = conversation
        .append_message(Some(user), MessageRole::Assistant, vec![], None, None)
        .unwrap();
    let second = conversation
        .append_message(Some(user), MessageRole::Assistant, vec![], None, None)
        .unwrap();
    let active_followup = conversation
        .append_message(Some(second), MessageRole::User, vec![], None, None)
        .unwrap();
    let active_leaf = conversation
        .append_message(
            Some(active_followup),
            MessageRole::Assistant,
            vec![],
            None,
            None,
        )
        .unwrap();

    let moved = conversation.step_branch_at_message(first, 1).unwrap();

    assert_eq!(moved.current, 2);
    assert_eq!(conversation.active_message_id, Some(active_leaf));
}

#[test]
fn branch_navigation_uses_nearest_ancestor_fork_for_a_nonfork_row() {
    let mut conversation = Conversation::new("ancestor branch");
    let root = conversation
        .append_message(None, MessageRole::User, vec![], None, None)
        .unwrap();
    let first_answer = conversation
        .append_message(Some(root), MessageRole::Assistant, vec![], None, None)
        .unwrap();
    let followup = conversation
        .append_message(Some(first_answer), MessageRole::User, vec![], None, None)
        .unwrap();
    let alternative_answer = conversation
        .append_message(Some(root), MessageRole::Assistant, vec![], None, None)
        .unwrap();

    let moved = conversation.step_branch_at_message(followup, 1).unwrap();

    assert_eq!(moved.current, 2);
    assert_eq!(conversation.active_message_id, Some(alternative_answer));
}

#[test]
fn branch_availability_is_reported_for_the_focused_row_and_direction() {
    let mut conversation = Conversation::new("branch availability");
    let user = conversation
        .append_message(None, MessageRole::User, vec![], None, None)
        .unwrap();
    let first = conversation
        .append_message(Some(user), MessageRole::Assistant, vec![], None, None)
        .unwrap();
    let second = conversation
        .append_message(Some(user), MessageRole::Assistant, vec![], None, None)
        .unwrap();

    assert!(!conversation.can_step_branch_at_message(first, -1));
    assert!(conversation.can_step_branch_at_message(first, 1));
    assert!(conversation.can_step_branch_at_message(second, -1));
    assert!(!conversation.can_step_branch_at_message(second, 1));
}

#[test]
fn text_attachment_content_block_roundtrips_with_filename_and_media_type() {
    let block = ContentBlock::Attachment(TextAttachment {
        name: "notes.md".into(),
        media_type: "text/markdown".into(),
        contents: "# draft".into(),
    });
    let value = serde_json::to_value(&block).unwrap();
    assert_eq!(value["type"], "attachment");
    assert_eq!(value["value"]["name"], "notes.md");
    assert_eq!(value["value"]["media_type"], "text/markdown");
    assert_eq!(
        serde_json::from_value::<ContentBlock>(value).unwrap(),
        block
    );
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
