use conversation_model::{
    ContentBlock, Conversation, ConversationId, MessageId, MessageRole, ModelError,
};
use omarchy_owui_provider_openai::{
    ChatStream, ModelInfo, OpenAICompatibleProvider, ProviderError,
};
use omarchy_owui_secret_storage::{
    CredentialId, KeyringSecretStore, SecretStorageError, SecretValue,
};
use omarchy_owui_storage::{ConversationSummary, ProviderProfile, SqliteRepository, StorageError};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;
use uuid::Uuid;

mod paths;
pub use paths::{database_path, DataDirectoryError};

#[derive(Debug, Error)]
pub enum AppCoreError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error(transparent)]
    SecretStorage(#[from] SecretStorageError),
    #[error(transparent)]
    Provider(#[from] ProviderError),
    #[error("provider profile {0} was not found")]
    ProviderProfileNotFound(Uuid),
    #[error("provider profile {0} has no default model")]
    MissingDefaultModel(Uuid),
    #[error("provider profile references missing credential {0}")]
    MissingCredential(CredentialId),
    #[error("saving provider profile failed ({storage_error}); credential cleanup failed ({cleanup_error})")]
    ProfileSaveRollback {
        storage_error: StorageError,
        cleanup_error: SecretStorageError,
    },
}

pub struct AppCore {
    repository: SqliteRepository,
    secret_store: KeyringSecretStore,
}

impl AppCore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, AppCoreError> {
        Ok(Self {
            repository: SqliteRepository::open(path)?,
            secret_store: KeyringSecretStore,
        })
    }

    pub fn create_conversation(
        &mut self,
        title: impl Into<String>,
    ) -> Result<Conversation, AppCoreError> {
        let conversation = Conversation::new(title);
        self.repository.save_conversation(&conversation)?;
        Ok(conversation)
    }

    pub fn append_message(
        &mut self,
        conversation: &mut Conversation,
        parent_id: Option<MessageId>,
        role: MessageRole,
        content_blocks: Vec<ContentBlock>,
        provider: Option<String>,
        model: Option<String>,
    ) -> Result<MessageId, AppCoreError> {
        let message_id =
            conversation.append_message(parent_id, role, content_blocks, provider, model)?;
        self.repository.save_conversation(conversation)?;
        Ok(message_id)
    }

    pub fn update_message_content(
        &mut self,
        conversation: &mut Conversation,
        message_id: MessageId,
        content_blocks: Vec<ContentBlock>,
        updated_at_ms: i64,
    ) -> Result<(), AppCoreError> {
        if !conversation
            .messages
            .iter()
            .any(|message| message.id == message_id)
        {
            return Err(StorageError::MessageNotFound {
                conversation_id: conversation.id,
                message_id,
            }
            .into());
        }

        let updated_at_ms = conversation.updated_at_ms.max(updated_at_ms);
        self.repository.update_message_content(
            conversation.id,
            message_id,
            content_blocks.clone(),
            updated_at_ms,
        )?;
        if let Some(message) = conversation
            .messages
            .iter_mut()
            .find(|message| message.id == message_id)
        {
            message.content_blocks = content_blocks;
        }
        conversation.updated_at_ms = updated_at_ms;
        Ok(())
    }

    pub fn load_conversation(
        &self,
        id: ConversationId,
    ) -> Result<Option<Conversation>, AppCoreError> {
        Ok(self.repository.load_conversation(id)?)
    }

    pub fn list_conversations(
        &self,
        limit: usize,
    ) -> Result<Vec<ConversationSummary>, AppCoreError> {
        Ok(self.repository.list_conversations(limit)?)
    }

    pub fn save_provider_profile(
        &mut self,
        name: impl Into<String>,
        base_url: impl Into<String>,
        default_model: Option<String>,
        api_key: Option<SecretValue>,
    ) -> Result<ProviderProfile, AppCoreError> {
        let name = name.into();
        let base_url = base_url.into();
        OpenAICompatibleProvider::new(&base_url, None)?;

        let credential_id = if let Some(api_key) = api_key {
            let credential_id = CredentialId::new();
            self.secret_store.store(credential_id, &api_key)?;
            Some(credential_id)
        } else {
            None
        };

        let now = now_ms();
        let profile = ProviderProfile {
            id: Uuid::new_v4(),
            name,
            base_url,
            default_model,
            credential_id,
            created_at_ms: now,
            updated_at_ms: now,
        };
        if let Err(storage_error) = self.repository.save_provider_profile(&profile) {
            if let Some(credential_id) = credential_id {
                if let Err(cleanup_error) = self.secret_store.delete(credential_id) {
                    return Err(AppCoreError::ProfileSaveRollback {
                        storage_error,
                        cleanup_error,
                    });
                }
            }
            return Err(storage_error.into());
        }
        Ok(profile)
    }

    pub fn load_provider_profile(&self, id: Uuid) -> Result<Option<ProviderProfile>, AppCoreError> {
        Ok(self.repository.load_provider_profile(id)?)
    }

    pub fn list_provider_profiles(&self) -> Result<Vec<ProviderProfile>, AppCoreError> {
        Ok(self.repository.list_provider_profiles()?)
    }

    pub async fn discover_models(&self, profile_id: Uuid) -> Result<Vec<ModelInfo>, AppCoreError> {
        let profile = self
            .load_provider_profile(profile_id)?
            .ok_or(AppCoreError::ProviderProfileNotFound(profile_id))?;
        Ok(self.provider_for_profile(&profile)?.list_models().await?)
    }

    fn provider_for_profile(
        &self,
        profile: &ProviderProfile,
    ) -> Result<OpenAICompatibleProvider, AppCoreError> {
        let api_key = match profile.credential_id {
            Some(credential_id) => Some(
                self.secret_store
                    .retrieve(credential_id)?
                    .ok_or(AppCoreError::MissingCredential(credential_id))?,
            ),
            None => None,
        };
        Ok(OpenAICompatibleProvider::new(&profile.base_url, api_key)?)
    }

    pub async fn stream_chat(
        &self,
        profile_id: Uuid,
        selected_model: &str,
        conversation: &Conversation,
    ) -> Result<ChatStream, AppCoreError> {
        let profile = self
            .load_provider_profile(profile_id)?
            .ok_or(AppCoreError::ProviderProfileNotFound(profile_id))?;
        let model = if selected_model.trim().is_empty() {
            profile
                .default_model
                .as_deref()
                .ok_or(AppCoreError::MissingDefaultModel(profile_id))?
        } else {
            selected_model
        };
        Ok(self
            .provider_for_profile(&profile)?
            .stream_chat(model, conversation)
            .await?)
    }

    pub fn credential_store(&self) -> &KeyringSecretStore {
        &self.secret_store
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or_default()
}
