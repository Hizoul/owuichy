use conversation_model::{ContentBlock, Conversation, MessageRole};
use futures_util::StreamExt;
use omarchy_owui_app_core::AppCore;
use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use std::path::PathBuf;
use std::time::Duration;
use uuid::Uuid;

const MODEL: &str = "nemotron-3-nano:30b-cloud";

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct CredentialCleanup {
    store: KeyringSecretStore,
    id: CredentialId,
}

impl Drop for CredentialCleanup {
    fn drop(&mut self) {
        let _ = self.store.delete(self.id);
    }
}

#[tokio::test]
#[ignore = "requires OLLAMA_API_KEY, live internet, and unlocked Secret Service"]
async fn streams_directly_to_ollama_cloud_and_persists_locally() {
    let api_key = std::env::var("OLLAMA_API_KEY").expect("OLLAMA_API_KEY must be set");
    let path = std::env::temp_dir().join(format!("omarchy-ollama-{}.sqlite3", Uuid::new_v4()));
    let _database_cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let profile = app
        .save_provider_profile(
            "Ollama Cloud live test",
            "https://ollama.com/v1",
            Some(MODEL.to_owned()),
            Some(SecretValue::new(api_key)),
        )
        .unwrap();
    let credential_id = profile.credential_id.expect("credential reference");
    let _credential_cleanup = CredentialCleanup {
        store: KeyringSecretStore,
        id: credential_id,
    };

    let models = tokio::time::timeout(Duration::from_secs(45), app.discover_models(profile.id))
        .await
        .expect("model discovery timed out")
        .expect("model discovery succeeded");
    assert!(!models.is_empty());

    let mut conversation = Conversation::new("Ollama Cloud smoke test");
    let user = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![ContentBlock::Text(
                "What is 2 + 2? Reply with only the number 4.".into(),
            )],
            None,
            None,
        )
        .unwrap();
    let mut stream = tokio::time::timeout(
        Duration::from_secs(90),
        app.stream_chat(profile.id, MODEL, &conversation),
    )
    .await
    .expect("completion request timed out")
    .expect("completion stream opened");
    let assistant = app
        .append_message(
            &mut conversation,
            Some(user),
            MessageRole::Assistant,
            vec![ContentBlock::Text(String::new())],
            Some("openai-compatible".into()),
            Some(MODEL.into()),
        )
        .unwrap();

    let mut content = String::new();
    let mut reasoning = String::new();
    while let Some(delta) = tokio::time::timeout(Duration::from_secs(90), stream.next())
        .await
        .expect("streaming response timed out")
    {
        let delta = delta.expect("stream delta received");
        if let Some(text) = delta.content {
            content.push_str(&text);
        }
        if let Some(text) = delta.reasoning {
            reasoning.push_str(&text);
        }
        let mut blocks = Vec::new();
        if !reasoning.is_empty() {
            blocks.push(ContentBlock::Reasoning(reasoning.clone()));
        }
        blocks.push(ContentBlock::Text(content.clone()));
        let updated_at = conversation.updated_at_ms + 1;
        app.update_message_content(&mut conversation, assistant, blocks, updated_at)
            .unwrap();
    }

    drop(app);
    let app = AppCore::open(&path).unwrap();
    let loaded = app.load_conversation(conversation.id).unwrap().unwrap();
    let assistant_message = loaded
        .messages
        .iter()
        .find(|message| message.id == assistant)
        .expect("assistant message persisted");
    assert!(assistant_message
        .content_blocks
        .iter()
        .any(|block| match block {
            ContentBlock::Text(text) => !text.trim().is_empty(),
            ContentBlock::Reasoning(text) => !text.trim().is_empty(),
            ContentBlock::Source(_) => false,
            ContentBlock::Attachment(_) => false,
        }));
}
