use conversation_model::{ContentBlock, ConversationId, MessageRole, SyncPolicy, TextAttachment};
use omarchy_owui_app_core::AppCore;
use omarchy_owui_storage::{
    OpenWebUiAuthMode, OpenWebUiInstance, SqliteRepository, StorageError, SyncQueueState,
};
use rusqlite::Connection;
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

#[test]
fn local_streaming_content_update_does_not_rewrite_conversation_metadata() {
    let path = std::env::temp_dir().join(format!(
        "omarchy-targeted-stream-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _cleanup = TemporaryDatabase(path.clone());
    let (conversation_id, assistant_id) = {
        let mut app = AppCore::open(&path).unwrap();
        let mut conversation = app.create_conversation("Targeted stream update").unwrap();
        let assistant = app
            .append_message(
                &mut conversation,
                None,
                MessageRole::Assistant,
                vec![ContentBlock::Text("partial".into())],
                Some("benchmark".into()),
                Some("synthetic".into()),
            )
            .unwrap();
        (conversation.id, assistant)
    };

    let connection = Connection::open(&path).unwrap();
    let latest_activity = i64::MAX - 2;
    connection
        .execute(
            "UPDATE conversations SET updated_at_ms = ?1 WHERE id = ?2",
            (latest_activity, conversation_id.to_string()),
        )
        .unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER reject_full_conversation_save
             BEFORE UPDATE OF title ON conversations
             BEGIN SELECT RAISE(ABORT, 'full conversation rewrite'); END;",
        )
        .unwrap();
    drop(connection);

    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.load_conversation(conversation_id).unwrap().unwrap();
    app.update_message_content(
        &mut conversation,
        assistant_id,
        vec![ContentBlock::Text("latest partial".into())],
        1,
    )
    .unwrap();
    drop(app);

    let app = AppCore::open(&path).unwrap();
    let persisted = app.load_conversation(conversation_id).unwrap().unwrap();
    assert_eq!(persisted.title, "Targeted stream update");
    assert_eq!(
        persisted.messages[0].content_blocks,
        vec![ContentBlock::Text("latest partial".into())]
    );
    assert_eq!(persisted.updated_at_ms, latest_activity);
}

#[test]
fn openwebui_streaming_content_update_does_not_rewrite_conversation_metadata() {
    let path = std::env::temp_dir().join(format!(
        "omarchy-targeted-openwebui-stream-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _cleanup = TemporaryDatabase(path.clone());
    let instance_id = Uuid::new_v4();
    let instance_key = instance_id.to_string();
    let (conversation_id, assistant_id) = {
        let mut app = AppCore::open(&path).unwrap();
        let mut conversation = app
            .create_conversation("Targeted Open WebUI update")
            .unwrap();
        conversation.sync_policy = SyncPolicy::Synced;
        conversation.sync_instance_id = Some(instance_key.clone());
        let assistant = conversation
            .append_message(
                None,
                MessageRole::Assistant,
                vec![ContentBlock::Text("partial".into())],
                Some("benchmark".into()),
                Some("openwebui".into()),
            )
            .unwrap();
        conversation.messages[0]
            .remote_mappings
            .insert(instance_key, "remote-assistant-id".into());
        SqliteRepository::open(&path)
            .unwrap()
            .save_conversation(&conversation)
            .unwrap();
        (conversation.id, assistant)
    };

    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER reject_full_openwebui_conversation_save
             BEFORE UPDATE OF title ON conversations
             BEGIN SELECT RAISE(ABORT, 'full conversation rewrite'); END;",
        )
        .unwrap();
    drop(connection);

    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.load_conversation(conversation_id).unwrap().unwrap();
    app.update_openwebui_assistant_content(
        &mut conversation,
        assistant_id,
        instance_id,
        "latest partial".into(),
    )
    .unwrap();
    drop(app);

    let app = AppCore::open(&path).unwrap();
    let persisted = app.load_conversation(conversation_id).unwrap().unwrap();
    assert_eq!(persisted.title, "Targeted Open WebUI update");
    assert_eq!(
        persisted.messages[0].content_blocks,
        vec![ContentBlock::Text("latest partial".into())]
    );
    assert_eq!(persisted.messages[0].timestamp_ms, persisted.updated_at_ms);
    assert!(app
        .search_conversations("latest partial", 10)
        .unwrap()
        .iter()
        .any(|result| result.conversation_id == conversation_id));
}

#[test]
fn synced_streaming_update_targets_one_message_and_preserves_outbox_state() {
    let path = std::env::temp_dir().join(format!(
        "omarchy-targeted-synced-stream-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _cleanup = TemporaryDatabase(path.clone());
    let instance_id = Uuid::new_v4();
    let mut repository = SqliteRepository::open(&path).unwrap();
    repository
        .save_openwebui_instance(&OpenWebUiInstance {
            id: instance_id,
            name: "Offline sync target".into(),
            base_url: "http://127.0.0.1:9".into(),
            email: None,
            auth_mode: OpenWebUiAuthMode::ApiKey,
            credential_id: omarchy_owui_secret_storage::CredentialId::new(),
            server_version: None,
            web_search: None,
            websocket: None,
            model_ids: Vec::new(),
            created_at_ms: 1,
            updated_at_ms: 1,
        })
        .unwrap();
    drop(repository);

    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.create_conversation("Synced Direct stream").unwrap();
    conversation = app
        .set_conversation_sync_policy(conversation.id, SyncPolicy::Synced, Some(instance_id))
        .unwrap();
    let assistant_id = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::Assistant,
            vec![ContentBlock::Text("partial".into())],
            Some("direct".into()),
            Some("local-model".into()),
        )
        .unwrap();
    let before = app
        .openwebui_sync_status(instance_id, conversation.id)
        .unwrap()
        .unwrap();
    assert_eq!(before.state, SyncQueueState::Pending);

    let mut repository = SqliteRepository::open(&path).unwrap();
    assert!(matches!(
        repository.update_message_content_and_enqueue_sync(
            conversation.id,
            assistant_id,
            vec![ContentBlock::Text("wrong backend".into())],
            "wrong-instance",
            2,
        ),
        Err(StorageError::SyncInstanceMismatch)
    ));
    drop(repository);

    let mut local_only = app.create_conversation("Local Only guard").unwrap();
    let local_message_id = app
        .append_message(
            &mut local_only,
            None,
            MessageRole::Assistant,
            vec![ContentBlock::Text("local".into())],
            None,
            None,
        )
        .unwrap();
    let mut repository = SqliteRepository::open(&path).unwrap();
    assert!(matches!(
        repository.update_message_content_and_enqueue_sync(
            local_only.id,
            local_message_id,
            vec![ContentBlock::Text("must not upload".into())],
            &instance_id.to_string(),
            3,
        ),
        Err(StorageError::SyncPolicyDoesNotAllowUpload)
    ));
    drop(repository);

    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER reject_full_synced_conversation_save
             BEFORE UPDATE OF title ON conversations
             BEGIN SELECT RAISE(ABORT, 'full conversation rewrite'); END;",
        )
        .unwrap();
    drop(connection);

    app.update_message_content(
        &mut conversation,
        assistant_id,
        vec![ContentBlock::Text("latest partial".into())],
        i64::MAX - 1,
    )
    .unwrap();
    let after = app
        .openwebui_sync_status(instance_id, conversation.id)
        .unwrap()
        .unwrap();
    assert_eq!(after.state, SyncQueueState::Pending);
    assert_eq!(after.generation, before.generation + 1);

    let connection = Connection::open(&path).unwrap();
    connection
        .execute(
            "UPDATE sync_queue SET state = 'conflict', last_error = ?1
             WHERE backend = ?2 AND object_type = 'conversation' AND object_id = ?3",
            ("synthetic conflict", &after.backend, &after.object_id),
        )
        .unwrap();
    drop(connection);
    app.update_message_content(
        &mut conversation,
        assistant_id,
        vec![ContentBlock::Text("partial after conflict".into())],
        i64::MAX,
    )
    .unwrap();
    let after_conflict = app
        .openwebui_sync_status(instance_id, conversation.id)
        .unwrap()
        .unwrap();
    assert_eq!(after_conflict.state, SyncQueueState::Conflict);
    assert_eq!(
        after_conflict.last_error.as_deref(),
        Some("synthetic conflict")
    );

    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER reject_outbox_generation_update
             BEFORE UPDATE OF generation ON sync_queue
             BEGIN SELECT RAISE(ABORT, 'outbox unavailable'); END;",
        )
        .unwrap();
    drop(connection);
    assert!(app
        .update_message_content(
            &mut conversation,
            assistant_id,
            vec![ContentBlock::Text("must roll back".into())],
            i64::MAX,
        )
        .is_err());
    let after_failed_flush = app
        .openwebui_sync_status(instance_id, conversation.id)
        .unwrap()
        .unwrap();
    assert_eq!(after_failed_flush.state, SyncQueueState::Conflict);
    assert_eq!(after_failed_flush.generation, after_conflict.generation);
    drop(app);

    let app = AppCore::open(&path).unwrap();
    let persisted = app.load_conversation(conversation.id).unwrap().unwrap();
    assert_eq!(persisted.title, "Synced Direct stream");
    assert_eq!(
        persisted.messages[0].content_blocks,
        vec![ContentBlock::Text("partial after conflict".into())]
    );
    assert!(app
        .search_conversations("partial after conflict", 10)
        .unwrap()
        .iter()
        .any(|result| result.conversation_id == conversation.id));
}
