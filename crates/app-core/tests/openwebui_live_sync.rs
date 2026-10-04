use conversation_model::{ContentBlock, MessageRole, SyncPolicy};
use omarchy_owui_app_core::AppCore;
use omarchy_owui_openwebui_protocol::{OpenWebUiAuth, OpenWebUiClient, OpenWebUiError};
use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use omarchy_owui_storage::SyncQueueState;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::runtime::Builder;
use uuid::Uuid;

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct CredentialCleanup(CredentialId);

impl Drop for CredentialCleanup {
    fn drop(&mut self) {
        let _ = KeyringSecretStore.delete(self.0);
    }
}

struct RemoteChatCleanup {
    client: Arc<OpenWebUiClient>,
    chat_id: Option<String>,
}

impl Drop for RemoteChatCleanup {
    fn drop(&mut self) {
        if let Some(chat_id) = self.chat_id.take() {
            let client = self.client.clone();
            let _ = std::thread::spawn(move || {
                if let Ok(runtime) = Builder::new_current_thread().enable_all().build() {
                    let _ = runtime.block_on(client.delete_chat(&chat_id));
                }
            })
            .join();
        }
    }
}

#[tokio::test]
#[ignore = "requires OWUI_USER/OWUI_PW, live network, and unlocked Secret Service"]
async fn live_upload_reads_back_exact_chat_then_deletes_only_its_probe() {
    let base_url =
        std::env::var("OWUI_BASE_URL").unwrap_or_else(|_| "https://chat.mmb2.click".to_owned());
    let email = std::env::var("OWUI_USER").expect("OWUI_USER must be provided in the environment");
    let password = std::env::var("OWUI_PW").expect("OWUI_PW must be provided in the environment");
    let database_path =
        std::env::temp_dir().join(format!("omarchy-live-sync-{}.sqlite3", Uuid::new_v4()));
    let _database_cleanup = TemporaryDatabase(database_path.clone());
    let mut app = AppCore::open(&database_path).unwrap();
    let instance = app
        .save_openwebui_instance(
            "Live sync acceptance probe",
            base_url.clone(),
            OpenWebUiAuth::Password {
                email: email.clone(),
                password: SecretValue::new(password.clone()),
            },
        )
        .unwrap();
    let _credential_cleanup = CredentialCleanup(instance.credential_id);
    app.discover_openwebui_capabilities(instance.id)
        .await
        .unwrap();

    if let Ok(remote_chat_id) = std::env::var("OWUI_LIVE_IMPORT_CHAT_ID") {
        let imported = app
            .import_openwebui_chat(instance.id, &remote_chat_id)
            .await
            .unwrap();
        assert!(!imported.messages.is_empty());
        assert_eq!(
            imported.remote_mappings.get(&instance.id.to_string()),
            Some(&remote_chat_id)
        );
        assert!(imported.messages.iter().all(|message| message
            .remote_mappings
            .contains_key(&instance.id.to_string())));
    }

    let client = Arc::new(
        OpenWebUiClient::new(
            &base_url,
            OpenWebUiAuth::Password {
                email: email.clone(),
                password: SecretValue::new(password.clone()),
            },
        )
        .unwrap(),
    );
    let mut cleanup = RemoteChatCleanup {
        client: client.clone(),
        chat_id: None,
    };
    let mut conversation = app
        .create_conversation("Live sync acceptance probe")
        .unwrap();
    app.append_message(
        &mut conversation,
        None,
        MessageRole::User,
        vec![ContentBlock::Text(
            "Disposable sync probe; safe to delete.".into(),
        )],
        None,
        None,
    )
    .unwrap();
    let user_message_id = conversation.active_message_id;
    app.append_message(
        &mut conversation,
        user_message_id,
        MessageRole::Assistant,
        vec![ContentBlock::Text("Readback verification response.".into())],
        Some("acceptance-probe".into()),
        Some("acceptance-probe".into()),
    )
    .unwrap();
    let local_id = conversation.id;
    let conversation = app
        .set_conversation_sync_policy(local_id, SyncPolicy::Synced, Some(instance.id))
        .unwrap();
    let queue = app
        .process_next_openwebui_sync(instance.id, 30_000)
        .await
        .unwrap()
        .expect("queued sync item should be processed");
    let stored = app.load_conversation(local_id).unwrap().unwrap();
    let remote_chat_id = stored.remote_mappings[&instance.id.to_string()].clone();
    cleanup.chat_id = Some(remote_chat_id.clone());
    let remote = client.get_chat(&remote_chat_id).await.unwrap();

    assert_eq!(queue.state, SyncQueueState::Completed);
    assert_eq!(stored.sync_policy, SyncPolicy::Synced);
    assert_eq!(stored.messages.len(), 2);
    assert_eq!(remote["id"], remote_chat_id);
    assert_eq!(remote["chat"]["title"], conversation.title);
    assert_eq!(
        remote["chat"]["history"]["currentId"],
        stored.messages[1].remote_mappings[&instance.id.to_string()]
    );
    assert_eq!(
        remote["chat"]["history"]["messages"]
            [stored.messages[0].remote_mappings[&instance.id.to_string()].as_str()]["content"],
        "Disposable sync probe; safe to delete."
    );
    assert_eq!(
        remote["chat"]["history"]["messages"]
            [stored.messages[1].remote_mappings[&instance.id.to_string()].as_str()]["content"],
        "Readback verification response."
    );

    client.delete_chat(&remote_chat_id).await.unwrap();
    let verify_deleted = OpenWebUiClient::new(
        &base_url,
        OpenWebUiAuth::Password {
            email,
            password: SecretValue::new(password),
        },
    )
    .unwrap();
    match verify_deleted.get_chat(&remote_chat_id).await {
        Err(OpenWebUiError::HttpStatus {
            status: 401 | 404, ..
        }) => cleanup.chat_id = None,
        Err(OpenWebUiError::HttpStatus { status, .. }) => {
            panic!("deleted disposable chat returned HTTP {status} on readback")
        }
        Err(error) => panic!("deleted disposable chat readback failed: {error}"),
        Ok(value) => panic!(
            "deleted disposable chat remained readable (empty={}, chat_missing={})",
            value.as_object().is_some_and(|object| object.is_empty()),
            value.get("chat").is_none_or(serde_json::Value::is_null)
        ),
    }
}
