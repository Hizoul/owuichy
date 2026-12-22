use conversation_model::{ContentBlock, Conversation, MessageRole, TextAttachment};
use owuichy_app_core::AppCore;
use owuichy_openwebui_protocol::{to_openwebui_chat, OpenWebUiAuth, OpenWebUiClient};
use owuichy_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use owuichy_storage::{SqliteRepository, SyncQueueState};
use reqwest::{Client, Method};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;
use tokio::runtime::Builder;
use uuid::Uuid;

struct LocalCleanup {
    database: PathBuf,
    credential: CredentialId,
}
impl Drop for LocalCleanup {
    fn drop(&mut self) {
        let _ = KeyringSecretStore.delete(self.credential);
        let _ = std::fs::remove_file(&self.database);
    }
}

struct RemoteProbe {
    http: Client,
    base_url: String,
    key: SecretValue,
    chat_id: Option<String>,
    folder_id: Option<String>,
    tag: String,
}
impl RemoteProbe {
    async fn json(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let mut request = self
            .http
            .request(method, format!("{}{}", self.base_url, path))
            .bearer_auth(self.key.expose_secret());
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request
            .send()
            .await
            .expect("metadata probe transport failed");
        assert!(
            response.status().is_success(),
            "metadata probe HTTP {}",
            response.status()
        );
        response.json().await.expect("metadata probe JSON failed")
    }
}
impl Drop for RemoteProbe {
    fn drop(&mut self) {
        if self.chat_id.is_none() && self.folder_id.is_none() {
            return;
        }
        let http = self.http.clone();
        let base = self.base_url.clone();
        let key = SecretValue::new(self.key.expose_secret());
        let chat = self.chat_id.take();
        let folder = self.folder_id.take();
        let tag = self.tag.clone();
        let _ = std::thread::spawn(move || {
            if let Ok(runtime) = Builder::new_current_thread().enable_all().build() {
                runtime.block_on(async move {
                    if let Some(chat) = chat {
                        let _ = http
                            .delete(format!("{base}/api/v1/chats/{chat}/tags"))
                            .bearer_auth(key.expose_secret())
                            .json(&json!({"name": tag}))
                            .send()
                            .await;
                        let _ = http
                            .delete(format!("{base}/api/v1/chats/{chat}"))
                            .bearer_auth(key.expose_secret())
                            .send()
                            .await;
                    }
                    if let Some(folder) = folder {
                        let _ = http
                            .delete(format!("{base}/api/v1/folders/{folder}"))
                            .query(&[("delete_contents", "false")])
                            .bearer_auth(key.expose_secret())
                            .send()
                            .await;
                    }
                });
            }
        })
        .join();
    }
}

#[tokio::test]
#[ignore = "requires OWUI_API_KEY, live network, and unlocked Secret Service"]
async fn live_mapped_update_preserves_pin_folder_tags_and_branch_metadata() {
    if live_tests_disabled() {
        return;
    }
    let base_url = std::env::var("OWUI_BASE_URL").expect("OWUI_BASE_URL required");
    let key = std::env::var("OWUI_API_KEY").expect("OWUI_API_KEY required");
    let client =
        OpenWebUiClient::new(&base_url, OpenWebUiAuth::ApiKey(SecretValue::new(&key))).unwrap();
    let config = client.get_config().await.unwrap();
    assert_eq!(
        config["version"].as_str(),
        Some("0.11.4"),
        "fixture is version-scoped"
    );
    let mut probe = RemoteProbe {
        http: Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap(),
        base_url: base_url.trim_end_matches('/').to_owned(),
        key: SecretValue::new(&key),
        chat_id: None,
        folder_id: None,
        tag: format!("metadata-probe-{}", Uuid::new_v4()),
    };
    let folder = probe
        .json(
            Method::POST,
            "/api/v1/folders/",
            Some(json!({
                "name": format!("Disposable metadata probe {}", Uuid::new_v4()),
                "parent_id": null, "data": null, "meta": null,
            })),
        )
        .await;
    let folder_id = folder["id"].as_str().expect("created folder id").to_owned();
    probe.folder_id = Some(folder_id.clone());
    let folders = probe.json(Method::GET, "/api/v1/folders/", None).await;
    assert!(folders
        .as_array()
        .unwrap()
        .iter()
        .any(|folder| folder["id"] == folder_id));

    let model = "nemotron-3-nano:30b";
    let mut seed = Conversation::new("Disposable metadata preservation probe");
    let user = seed
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text("Safe disposable fixture".into())],
            None,
            None,
        )
        .unwrap();
    let inactive = seed
        .append_message(
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Inactive fixture answer".into())],
            None,
            Some(model.into()),
        )
        .unwrap();
    seed.append_message(
        Some(user),
        MessageRole::Assistant,
        vec![ContentBlock::Text("Active fixture answer".into())],
        None,
        Some(model.into()),
    )
    .unwrap();
    let mut payload = to_openwebui_chat(&seed, model, &HashMap::new()).unwrap();
    payload["folder_id"] = json!(folder_id);
    payload["chat"]["params"] = json!({"temperature": 0.35});
    payload["chat"]["vendor_fixture"] = json!({"retained": ["opaque", "metadata"]});
    payload["chat"]["history"]["messages"][inactive.to_string()]["annotation"] =
        json!({"retained": true});
    let created = client.create_chat(&payload).await.unwrap();
    let chat_id = created["id"].as_str().expect("created chat id").to_owned();
    probe.chat_id = Some(chat_id.clone());
    eprintln!("disposable metadata chat={chat_id}, folder={folder_id}");
    probe
        .json(Method::POST, &format!("/api/v1/chats/{chat_id}/pin"), None)
        .await;
    probe
        .json(
            Method::POST,
            &format!("/api/v1/chats/{chat_id}/tags"),
            Some(json!({"name": probe.tag})),
        )
        .await;
    let before = client.get_chat(&chat_id).await.unwrap();
    assert_eq!(before["pinned"], true);
    assert_eq!(before["folder_id"], folder_id);
    let tags = probe
        .json(Method::GET, &format!("/api/v1/chats/{chat_id}/tags"), None)
        .await;
    assert!(tags
        .as_array()
        .unwrap()
        .iter()
        .any(|tag| tag["name"] == probe.tag));

    let database =
        std::env::temp_dir().join(format!("omarchy-live-metadata-{}.sqlite3", Uuid::new_v4()));
    let mut app = AppCore::open(&database).unwrap();
    let instance = app
        .save_openwebui_instance(
            "Disposable metadata probe",
            &base_url,
            OpenWebUiAuth::ApiKey(SecretValue::new(&key)),
        )
        .unwrap();
    let _local_cleanup = LocalCleanup {
        database: database.clone(),
        credential: instance.credential_id,
    };
    let imported = app
        .import_openwebui_chat(instance.id, &chat_id)
        .await
        .unwrap();
    drop(app);
    let mut app = AppCore::open(&database).unwrap();
    app.rename_conversation(imported.id, "Metadata survives native update")
        .unwrap();
    let mut local = app.load_conversation(imported.id).unwrap().unwrap();
    let parent = local.active_message_id;
    let next_user = app
        .append_message(
            &mut local,
            parent,
            MessageRole::User,
            vec![
                ContentBlock::Text("Keep the attachment structured".into()),
                ContentBlock::Attachment(TextAttachment {
                    name: "notes.md".into(),
                    media_type: "text/markdown".into(),
                    contents: "Safe fixture text".into(),
                }),
            ],
            Some("synthetic-direct-profile".into()),
            Some(model.into()),
        )
        .unwrap();
    let next_answer = app
        .append_message(
            &mut local,
            Some(next_user),
            MessageRole::Assistant,
            vec![
                ContentBlock::Reasoning("Synthetic private reasoning fixture".into()),
                ContentBlock::Text("Synthetic direct-route fixture answer".into()),
            ],
            Some("synthetic-direct-profile".into()),
            Some(model.into()),
        )
        .unwrap();
    let processed = app
        .process_next_openwebui_sync(instance.id, 30_000)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        processed.state,
        SyncQueueState::Completed,
        "{:?}",
        processed.last_error
    );
    let after = client.get_chat(&chat_id).await.unwrap();
    for key in [
        "meta",
        "pinned",
        "folder_id",
        "archived",
        "share_id",
        "variables",
    ] {
        assert_eq!(after[key], before[key], "preserve outer {key}");
    }
    assert_eq!(after["chat"]["title"], "Metadata survives native update");
    for key in ["params", "vendor_fixture", "models"] {
        assert_eq!(after["chat"][key], before["chat"][key]);
    }
    for (id, message) in before["chat"]["history"]["messages"].as_object().unwrap() {
        let mut expected = message.clone();
        if message["id"] == seed.active_message_id.unwrap().to_string() {
            expected["childrenIds"] = json!([next_user.to_string()]);
        }
        let mut actual = after["chat"]["history"]["messages"][id].clone();
        for message in [&mut expected, &mut actual] {
            message["childrenIds"]
                .as_array_mut()
                .unwrap()
                .sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        }
        assert_eq!(actual, expected, "preserve branch {id}");
    }
    assert_eq!(
        after["chat"]["history"]["currentId"],
        next_answer.to_string()
    );
    assert_eq!(
        after["chat"]["history"]["messages"][next_answer.to_string()]["output"][0]["type"],
        "reasoning"
    );
    assert_eq!(
        after["chat"]["history"]["messages"][next_answer.to_string()]["output"][0]["content"][0]
            ["text"],
        "Synthetic private reasoning fixture"
    );
    let tags = probe
        .json(Method::GET, &format!("/api/v1/chats/{chat_id}/tags"), None)
        .await;
    assert!(tags
        .as_array()
        .unwrap()
        .iter()
        .any(|tag| tag["name"] == probe.tag));
    let stored = app.load_conversation(imported.id).unwrap().unwrap();
    for id in [next_user, next_answer] {
        let message = stored
            .messages
            .iter()
            .find(|message| message.id == id)
            .unwrap();
        assert_eq!(
            message.provider.as_deref(),
            Some("synthetic-direct-profile")
        );
        assert_eq!(message.model.as_deref(), Some(model));
    }
    assert!(stored
        .messages
        .iter()
        .find(|message| message.id == next_answer)
        .unwrap()
        .content_blocks
        .contains(&ContentBlock::Reasoning(
            "Synthetic private reasoning fixture".into()
        )));
    assert_eq!(
        stored
            .messages
            .iter()
            .find(|message| message.id == next_user)
            .unwrap()
            .content_blocks,
        local
            .messages
            .iter()
            .find(|message| message.id == next_user)
            .unwrap()
            .content_blocks
    );
    let (base, _) = SqliteRepository::open(&database)
        .unwrap()
        .load_sync_base(&instance.id.to_string(), imported.id)
        .unwrap()
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&base).unwrap(), after);

    probe
        .json(
            Method::DELETE,
            &format!("/api/v1/chats/{chat_id}/tags"),
            Some(json!({"name": probe.tag})),
        )
        .await;
    let tags = probe
        .json(Method::GET, &format!("/api/v1/chats/{chat_id}/tags"), None)
        .await;
    assert!(!tags
        .as_array()
        .unwrap()
        .iter()
        .any(|tag| tag["name"] == probe.tag));
    client.delete_chat(&chat_id).await.unwrap();
    assert!(client.get_chat(&chat_id).await.is_err());
    let remaining = probe
        .json(
            Method::GET,
            &format!("/api/v1/chats/folder/{folder_id}"),
            None,
        )
        .await;
    assert!(!remaining
        .as_array()
        .unwrap()
        .iter()
        .any(|chat| chat["id"] == chat_id));
    probe.chat_id = None;
    probe
        .json(
            Method::DELETE,
            &format!("/api/v1/folders/{folder_id}?delete_contents=false"),
            None,
        )
        .await;
    let remaining = probe.json(Method::GET, "/api/v1/folders/", None).await;
    assert!(!remaining
        .as_array()
        .unwrap()
        .iter()
        .any(|folder| folder["id"] == folder_id));
    probe.folder_id = None;
    eprintln!("metadata preservation and exact owned-resource cleanup verified");
}

/// Live Open WebUI tests call a real server and can incur inference cost, so they
/// run only when OWUI_LIVE_TESTS=1 is set explicitly.
fn live_tests_disabled() -> bool {
    if std::env::var("OWUI_LIVE_TESTS").as_deref() == Ok("1") {
        return false;
    }
    eprintln!(
        "skipped live Open WebUI test: set OWUI_LIVE_TESTS=1 to run it (incurs inference cost)"
    );
    true
}
