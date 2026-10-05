use conversation_model::{ContentBlock, ConversationId, MessageRole, SyncPolicy};
use omarchy_owui_app_core::{AppCore, AppCoreError};
use omarchy_owui_storage::SqliteRepository;
use uuid::Uuid;

struct TemporaryDatabase(std::path::PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn open_app() -> (AppCore, TemporaryDatabase) {
    let path = std::env::temp_dir().join(format!("omarchy-sync-policy-{}.sqlite3", Uuid::new_v4()));
    let cleanup = TemporaryDatabase(path.clone());
    (AppCore::open(path).unwrap(), cleanup)
}

#[test]
fn synced_policy_requires_a_configured_instance_and_leaves_local_policy_unchanged() {
    let (mut app, _cleanup) = open_app();
    let conversation = app.create_conversation("Default local").unwrap();

    let result = app.set_conversation_sync_policy(conversation.id, SyncPolicy::Synced, None);

    assert!(matches!(result, Err(AppCoreError::SyncInstanceRequired)));
    let loaded = app.load_conversation(conversation.id).unwrap().unwrap();
    assert_eq!(loaded.sync_policy, SyncPolicy::LocalOnly);
    assert_eq!(loaded.sync_instance_id, None);
}

#[tokio::test]
async fn web_search_refuses_local_only_conversations_before_network_access() {
    let (mut app, _cleanup) = open_app();
    let conversation = app.create_conversation("Local stays local").unwrap();

    let result = app
        .start_openwebui_search(
            Uuid::new_v4(),
            conversation.id,
            "model-a",
            Uuid::new_v4(),
            Uuid::new_v4(),
            vec![],
        )
        .await;

    assert!(matches!(
        result,
        Err(AppCoreError::SyncPolicyDoesNotAllowUpload)
    ));
}

#[tokio::test]
async fn openwebui_mode_refuses_local_only_conversations_before_network_access() {
    let (mut app, _cleanup) = open_app();
    let conversation = app.create_conversation("Local stays local").unwrap();

    let result = app
        .start_openwebui_chat(
            Uuid::new_v4(),
            conversation.id,
            "model-a",
            Uuid::new_v4(),
            Uuid::new_v4(),
            vec![],
        )
        .await;
    assert!(matches!(
        result,
        Err(AppCoreError::SyncPolicyDoesNotAllowUpload)
    ));

    let stop_result = app
        .stop_openwebui_chat_task(Uuid::new_v4(), conversation.id)
        .await;
    assert!(matches!(
        stop_result,
        Err(AppCoreError::SyncPolicyDoesNotAllowUpload)
    ));
}

#[test]
fn temporary_policy_keeps_chat_in_session_memory_and_out_of_sqlite() {
    let (mut app, _cleanup) = open_app();
    let conversation = app.create_conversation("Persistent").unwrap();

    let result = app.set_conversation_sync_policy(conversation.id, SyncPolicy::Temporary, None);

    assert_eq!(result.unwrap().sync_policy, SyncPolicy::Temporary);
    let mut session_copy = app
        .load_conversation(ConversationId(conversation.id.0))
        .unwrap()
        .unwrap();
    assert_eq!(session_copy.sync_policy, SyncPolicy::Temporary);
    app.append_message(
        &mut session_copy,
        None,
        MessageRole::User,
        vec![ContentBlock::Text("memory only".into())],
        None,
        None,
    )
    .unwrap();
    let mut second_handle = AppCore::open(&_cleanup.0).unwrap();
    assert_eq!(
        second_handle
            .load_conversation(conversation.id)
            .unwrap()
            .unwrap()
            .messages[0]
            .content_blocks,
        vec![ContentBlock::Text("memory only".into())]
    );
    assert!(second_handle
        .list_conversations(10)
        .unwrap()
        .iter()
        .any(|summary| summary.id == conversation.id));
    assert!(SqliteRepository::open(&_cleanup.0)
        .unwrap()
        .load_conversation(conversation.id)
        .unwrap()
        .is_none());
    second_handle
        .set_conversation_sync_policy(conversation.id, SyncPolicy::LocalOnly, None)
        .unwrap();
    assert!(SqliteRepository::open(&_cleanup.0)
        .unwrap()
        .load_conversation(conversation.id)
        .unwrap()
        .is_some());
}
