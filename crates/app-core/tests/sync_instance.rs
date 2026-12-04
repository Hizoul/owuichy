use owuichy_app_core::{AppCore, AppCoreError};
use uuid::Uuid;

struct TemporaryDatabase(std::path::PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn open_app() -> (AppCore, TemporaryDatabase) {
    let path =
        std::env::temp_dir().join(format!("owuichy-sync-instance-{}.sqlite3", Uuid::new_v4()));
    let cleanup = TemporaryDatabase(path.clone());
    (AppCore::open(path).unwrap(), cleanup)
}

#[tokio::test]
async fn web_search_refuses_unattached_conversations_before_network_access() {
    let (mut app, _cleanup) = open_app();
    let conversation = app.create_conversation("Not attached to a server").unwrap();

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

    assert!(matches!(result, Err(AppCoreError::ConversationNotSynced)));
}

#[tokio::test]
async fn openwebui_mode_refuses_unattached_conversations_before_network_access() {
    let (mut app, _cleanup) = open_app();
    let conversation = app.create_conversation("Not attached to a server").unwrap();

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
    assert!(matches!(result, Err(AppCoreError::ConversationNotSynced)));

    let stop_result = app
        .stop_openwebui_chat_task(Uuid::new_v4(), conversation.id)
        .await;
    assert!(matches!(
        stop_result,
        Err(AppCoreError::ConversationNotSynced)
    ));
}
