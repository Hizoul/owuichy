use conversation_model::{ContentBlock, ConversationId, MessageRole, TextAttachment};
use omarchy_owui_app_core::AppCore;
use std::path::PathBuf;
use uuid::Uuid;

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn local_conversation_survives_app_core_reopen() {
    let path = std::env::temp_dir().join(format!("omarchy-core-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());

    let id: ConversationId = {
        let mut app = AppCore::open(&path).unwrap();
        app.create_conversation("Local-first chat").unwrap().id
    };

    let app = AppCore::open(&path).unwrap();
    let listed = app.list_conversations(10).unwrap();
    let loaded = app.load_conversation(id).unwrap().unwrap();

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);
    assert_eq!(loaded.title, "Local-first chat");
}

#[test]
fn renaming_a_local_conversation_persists_the_new_title() {
    let path = std::env::temp_dir().join(format!("omarchy-rename-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let id = {
        let mut app = AppCore::open(&path).unwrap();
        let conversation = app.create_conversation("Old title").unwrap();
        app.rename_conversation(conversation.id, "Renamed chat")
            .unwrap();
        conversation.id
    };

    let app = AppCore::open(&path).unwrap();
    let loaded = app.load_conversation(id).unwrap().unwrap();
    let listed = app.list_conversations(10).unwrap();

    assert_eq!(loaded.title, "Renamed chat");
    assert_eq!(listed[0].title, "Renamed chat");
}

#[test]
fn app_core_appends_turn_messages_to_local_history() {
    let path = std::env::temp_dir().join(format!("omarchy-turn-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.create_conversation("Turn persistence").unwrap();
    let user = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let assistant = app
        .append_message(
            &mut conversation,
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Answer".into())],
            Some("openai-compatible".into()),
            Some("test-model".into()),
        )
        .unwrap();
    drop(app);

    let app = AppCore::open(&path).unwrap();
    let loaded = app.load_conversation(conversation.id).unwrap().unwrap();

    assert_eq!(loaded.messages.len(), 2);
    assert_eq!(loaded.messages[0].parent_id, None);
    assert_eq!(loaded.messages[1].parent_id, Some(user));
    assert_eq!(loaded.active_message_id, Some(assistant));
}

#[test]
fn edited_user_turn_creates_a_sibling_and_preserves_the_original_branch() {
    let path = std::env::temp_dir().join(format!("omarchy-edit-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.create_conversation("Edit branch").unwrap();
    let original_user = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![
                ContentBlock::Text("Original question".into()),
                ContentBlock::Attachment(TextAttachment {
                    name: "notes.md".into(),
                    media_type: "text/markdown".into(),
                    contents: "# notes".into(),
                }),
            ],
            None,
            None,
        )
        .unwrap();
    let original_assistant = app
        .append_message(
            &mut conversation,
            Some(original_user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Original answer".into())],
            None,
            None,
        )
        .unwrap();

    let extra_attachment = TextAttachment {
        name: "table.csv".into(),
        media_type: "text/csv".into(),
        contents: "a,b\n1,2".into(),
    };
    let edited_user = app
        .append_edited_user_message(
            &mut conversation,
            original_user,
            "Revised question".into(),
            vec![extra_attachment.clone()],
        )
        .unwrap();
    let branch_state = conversation.branch_navigation_state().unwrap();
    assert_eq!(branch_state.current, 2);
    assert_eq!(branch_state.total, 2);
    let loaded = app.load_conversation(conversation.id).unwrap().unwrap();

    assert_eq!(loaded.active_message_id, Some(edited_user));
    assert_eq!(loaded.messages.len(), 3);
    assert_eq!(
        loaded
            .messages
            .iter()
            .find(|message| message.id == original_user)
            .unwrap()
            .content_blocks,
        vec![
            ContentBlock::Text("Original question".into()),
            ContentBlock::Attachment(TextAttachment {
                name: "notes.md".into(),
                media_type: "text/markdown".into(),
                contents: "# notes".into(),
            }),
        ]
    );
    assert_eq!(
        loaded
            .messages
            .iter()
            .find(|message| message.id == edited_user)
            .unwrap()
            .content_blocks
            .get(1),
        Some(&ContentBlock::Attachment(TextAttachment {
            name: "notes.md".into(),
            media_type: "text/markdown".into(),
            contents: "# notes".into(),
        }))
    );
    assert_eq!(
        loaded
            .messages
            .iter()
            .find(|message| message.id == edited_user)
            .unwrap()
            .content_blocks
            .get(2),
        Some(&ContentBlock::Attachment(extra_attachment))
    );
    assert_eq!(
        loaded
            .messages
            .iter()
            .find(|message| message.id == original_assistant)
            .unwrap()
            .parent_id,
        Some(original_user)
    );
    assert_eq!(
        loaded
            .messages
            .iter()
            .find(|message| message.id == edited_user)
            .unwrap()
            .parent_id,
        None
    );
}

#[test]
fn regeneration_resolves_the_user_parent_without_mutating_the_existing_branch() {
    let path = std::env::temp_dir().join(format!("omarchy-regenerate-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.create_conversation("Regeneration").unwrap();
    let user = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let assistant = app
        .append_message(
            &mut conversation,
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Original answer".into())],
            None,
            None,
        )
        .unwrap();

    assert_eq!(
        app.regeneration_parent(&conversation, assistant).unwrap(),
        user
    );
    assert!(app.regeneration_parent(&conversation, user).is_err());
    assert_eq!(conversation.active_message_id, Some(assistant));
    assert_eq!(conversation.messages.len(), 2);
    let regenerated = app
        .append_message(
            &mut conversation,
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Regenerated answer".into())],
            None,
            None,
        )
        .unwrap();
    assert_eq!(conversation.active_message_id, Some(regenerated));
    assert_eq!(conversation.messages.len(), 3);
    assert_eq!(conversation.branch_navigation_state().unwrap().total, 2);
}

#[test]
fn app_core_navigates_alternative_branches_and_persists_the_selected_leaf() {
    let path = std::env::temp_dir().join(format!("omarchy-branch-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.create_conversation("Branch navigation").unwrap();
    let user = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let first_answer = app
        .append_message(
            &mut conversation,
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("First answer".into())],
            None,
            None,
        )
        .unwrap();
    let follow_up = app
        .append_message(
            &mut conversation,
            Some(first_answer),
            MessageRole::User,
            vec![ContentBlock::Text("Follow-up".into())],
            None,
            None,
        )
        .unwrap();
    let first_branch_leaf = app
        .append_message(
            &mut conversation,
            Some(follow_up),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Follow-up answer".into())],
            None,
            None,
        )
        .unwrap();
    let second_answer = app
        .append_message(
            &mut conversation,
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Alternative answer".into())],
            None,
            None,
        )
        .unwrap();

    let (selected, position) = app
        .navigate_active_branch(conversation.id, -1)
        .unwrap()
        .unwrap();
    assert_eq!(position.current, 1);
    assert_eq!(position.total, 2);
    assert_eq!(selected.active_message_id, Some(first_branch_leaf));
    drop(app);

    let app = AppCore::open(&path).unwrap();
    let reloaded = app.load_conversation(conversation.id).unwrap().unwrap();
    assert_eq!(reloaded.active_message_id, Some(first_branch_leaf));
    assert_eq!(reloaded.messages.len(), 5);
    assert!(reloaded
        .messages
        .iter()
        .any(|message| message.id == second_answer));
}

#[test]
fn app_core_navigates_branch_from_transcript_cursor_index() {
    let path =
        std::env::temp_dir().join(format!("omarchy-focused-branch-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app
        .create_conversation("Focused branch navigation")
        .unwrap();
    let user = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![],
            None,
            None,
        )
        .unwrap();
    let first_answer = app
        .append_message(
            &mut conversation,
            Some(user),
            MessageRole::Assistant,
            vec![],
            None,
            None,
        )
        .unwrap();
    let second_answer = app
        .append_message(
            &mut conversation,
            Some(user),
            MessageRole::Assistant,
            vec![],
            None,
            None,
        )
        .unwrap();

    assert!(app
        .can_navigate_branch_at_index(conversation.id, 1, -1)
        .unwrap());
    assert!(!app
        .can_navigate_branch_at_index(conversation.id, 1, 1)
        .unwrap());

    let (selected, position) = app
        .navigate_branch_at_index(conversation.id, 1, -1)
        .unwrap()
        .unwrap();

    assert_eq!(position.current, 1);
    assert_eq!(position.total, 2);
    assert_eq!(selected.active_message_id, Some(first_answer));
    assert!(selected
        .messages
        .iter()
        .any(|message| message.id == second_answer));
}

#[test]
fn app_core_updates_streaming_content_in_place() {
    let path = std::env::temp_dir().join(format!("omarchy-update-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.create_conversation("Streaming persistence").unwrap();
    let user = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Question".into())],
            None,
            None,
        )
        .unwrap();
    let assistant = app
        .append_message(
            &mut conversation,
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text(String::new())],
            Some("openai-compatible".into()),
            Some("test-model".into()),
        )
        .unwrap();
    let updated_at = conversation.updated_at_ms + 1;

    app.update_message_content(
        &mut conversation,
        assistant,
        vec![ContentBlock::Text("partial response".into())],
        updated_at,
    )
    .unwrap();
    drop(app);

    let app = AppCore::open(&path).unwrap();
    let loaded = app.load_conversation(conversation.id).unwrap().unwrap();

    assert_eq!(loaded.messages.len(), 2);
    assert_eq!(loaded.messages[1].id, assistant);
    assert_eq!(
        loaded.messages[1].content_blocks,
        vec![ContentBlock::Text("partial response".into())]
    );
    assert_eq!(loaded.updated_at_ms, updated_at);
}
