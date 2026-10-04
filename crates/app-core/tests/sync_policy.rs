use conversation_model::{ConversationId, SyncPolicy};
use omarchy_owui_app_core::{AppCore, AppCoreError};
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

#[test]
fn temporary_policy_fails_closed_until_session_only_storage_is_available() {
    let (mut app, _cleanup) = open_app();
    let conversation = app.create_conversation("Persistent").unwrap();

    let result = app.set_conversation_sync_policy(conversation.id, SyncPolicy::Temporary, None);

    assert!(matches!(
        result,
        Err(AppCoreError::TemporaryPolicyUnavailable)
    ));
    let loaded = app
        .load_conversation(ConversationId(conversation.id.0))
        .unwrap()
        .unwrap();
    assert_eq!(loaded.sync_policy, SyncPolicy::LocalOnly);
}
