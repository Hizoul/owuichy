use conversation_model::{
    BranchNavigationState, ContentBlock, Conversation, ConversationId, GenerationRoute,
    GenerationState, MessageId, MessageRole, ModelError, SyncPolicy, TextAttachment,
};
use owuichy_openwebui_protocol::{
    from_openwebui_chat, openwebui_chat_title, preserve_openwebui_chat_metadata, to_openwebui_chat,
    validate_openwebui_chat_readback, OpenWebUiAuth, OpenWebUiCapabilities, OpenWebUiClient,
    OpenWebUiCompletionRequest, OpenWebUiCompletionStream, OpenWebUiError,
};
use owuichy_provider_openai::{ChatStream, ModelInfo, OpenAICompatibleProvider, ProviderError};
use owuichy_secret_storage::{CredentialId, KeyringSecretStore, SecretStorageError, SecretValue};
use owuichy_storage::{
    ConversationSearchResult, ConversationSummary, IncomingRemoteDeletion, OpenWebUiAuthMode,
    OpenWebUiInstance, ProviderProfile, SqliteRepository, StorageError, SyncObjectType,
    SyncOperation, SyncQueueItem, SyncQueueState, INCOMING_REMOTE_DELETION_CONFLICT,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;
use uuid::Uuid;

mod paths;
pub use paths::{database_path, DataDirectoryError};

static TEMPORARY_CONVERSATIONS: OnceLock<Mutex<HashMap<ConversationId, Conversation>>> =
    OnceLock::new();
static TEMPORARY_COMPOSER_DRAFTS: OnceLock<Mutex<HashMap<ConversationId, String>>> =
    OnceLock::new();

fn temporary_conversations() -> &'static Mutex<HashMap<ConversationId, Conversation>> {
    TEMPORARY_CONVERSATIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn temporary_composer_drafts() -> &'static Mutex<HashMap<ConversationId, String>> {
    TEMPORARY_COMPOSER_DRAFTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn searchable_blocks(blocks: &[ContentBlock]) -> String {
    blocks
        .iter()
        .map(|block| match block {
            ContentBlock::Text(text) | ContentBlock::Reasoning(text) => text.clone(),
            ContentBlock::Source(source) => format!(
                "{} {} {}",
                source.title,
                source.url,
                source.snippet.as_deref().unwrap_or_default()
            ),
            ContentBlock::Attachment(attachment) => {
                format!("{} {}", attachment.name, attachment.contents)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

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
    #[error(transparent)]
    OpenWebUi(#[from] OpenWebUiError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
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
    #[error("Open WebUI instance {0} was not found")]
    OpenWebUiInstanceNotFound(Uuid),
    #[error("conversation {0} was not found")]
    ConversationNotFound(ConversationId),
    #[error("conversation title cannot be empty")]
    InvalidConversationTitle,
    #[error("message {0} is not an editable user message in this conversation")]
    InvalidEditSourceMessage(MessageId),
    #[error("message {0} is not a regeneratable assistant response")]
    InvalidRegenerationSourceMessage(MessageId),
    #[error("message {0} is not an assistant generation placeholder")]
    InvalidGenerationTarget(MessageId),
    #[error("assistant generation {0} is already running")]
    GenerationAlreadyRunning(MessageId),
    #[error("assistant generation {0} is not running")]
    GenerationNotRunning(MessageId),
    #[error("{0:?} is not a terminal generation state")]
    InvalidGenerationCompletionState(GenerationState),
    #[error("assistant generation owner cannot be empty")]
    EmptyGenerationOwner,
    #[error("Open WebUI remote read-back did not preserve the uploaded message identities")]
    RemoteMessageIdentityMismatch,
    #[error("remote chat changed or has no saved base; re-import or review before retrying")]
    RemoteChatDiverged,
    #[error("remote chat creation outcome is unknown")]
    AmbiguousRemoteCreate,
    #[error("conversation changed while synchronization was in flight")]
    ConcurrentConversationEdit,
    #[error("choose an Open WebUI instance before setting this conversation to Synced")]
    SyncInstanceRequired,
    #[error("this conversation's sync policy does not permit upload")]
    SyncPolicyDoesNotAllowUpload,
    #[error("this conversation has no Open WebUI sync conflict to resolve")]
    SyncConflictNotFound,
    #[error("this conversation has no confirmed remote deletion to resolve")]
    RemoteDeletionNotFound,
    #[error("this conversation has a confirmed remote deletion; upload is blocked")]
    IncomingRemoteDeletionBlocksUpload,
    #[error("the selected Open WebUI instance does not advertise Web Search")]
    WebSearchUnavailable,
    #[error("the conversation has no synchronized Open WebUI chat mapping")]
    OpenWebUiChatNotSynchronized,
    #[error("the conversation did not reach a synchronized state before the Open WebUI request")]
    OpenWebUiSyncNotReady,
    #[error("Open WebUI still reports an active task for this chat")]
    OpenWebUiTaskStillActive,
    #[error("the local Open WebUI assistant message was not found or has no remote identity")]
    OpenWebUiAssistantNotFound,
    #[error("sync queue entry {0} was not found")]
    SyncQueueItemNotFound(Uuid),
    #[error("sync queue conversation id is invalid: {0}")]
    InvalidSyncConversationId(String),
    #[error("Open WebUI instance save failed ({storage_error}); new credential cleanup failed ({cleanup_error})")]
    OpenWebUiInstanceSaveRollback {
        storage_error: StorageError,
        cleanup_error: SecretStorageError,
    },
    #[error("Open WebUI instance was saved but old credential cleanup failed ({0})")]
    OpenWebUiCredentialCleanup(SecretStorageError),
}

/// State of an in-progress incremental Open WebUI reconciliation.
pub struct OpenWebUiReconcileRun {
    instance_id: Uuid,
    instance_key: String,
    client: OpenWebUiClient,
    target_conversation: Option<ConversationId>,
    remote_chat_ids: Vec<String>,
    remote_chat_id_set: HashSet<String>,
    listed_updated_at: HashMap<String, i64>,
    next: usize,
    skipped_unchanged: usize,
    reconciled: Vec<Conversation>,
    list_duration: Duration,
}

impl OpenWebUiReconcileRun {
    pub fn total(&self) -> usize {
        self.remote_chat_ids.len()
    }
    pub fn processed(&self) -> usize {
        self.next
    }
    pub fn skipped_unchanged(&self) -> usize {
        self.skipped_unchanged
    }
    pub fn list_duration(&self) -> Duration {
        self.list_duration
    }
    pub fn is_fetch_complete(&self) -> bool {
        self.next >= self.remote_chat_ids.len()
    }
    pub fn changed(&self) -> &[Conversation] {
        &self.reconciled
    }
}

pub struct AppCore {
    repository: SqliteRepository,
    secret_store: KeyringSecretStore,
}

struct OpenWebUiTurnRequest {
    instance_id: Uuid,
    conversation_id: ConversationId,
    selected_model: String,
    assistant_id: Uuid,
    session_id: Uuid,
    messages: Vec<Value>,
    web_search_enabled: bool,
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

    pub fn rename_conversation(
        &mut self,
        conversation_id: ConversationId,
        title: &str,
    ) -> Result<(), AppCoreError> {
        if title.trim().is_empty() {
            return Err(AppCoreError::InvalidConversationTitle);
        }
        let mut conversation = self
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        conversation.title = title.trim().to_owned();
        conversation.updated_at_ms = conversation.updated_at_ms.max(now_ms());
        self.save_conversation_by_policy(&conversation)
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
        self.save_conversation_by_policy(conversation)?;
        Ok(message_id)
    }

    pub fn append_edited_user_message(
        &mut self,
        conversation: &mut Conversation,
        original_user_id: MessageId,
        revised_text: String,
        additional_attachments: Vec<TextAttachment>,
    ) -> Result<MessageId, AppCoreError> {
        let original_user = conversation
            .messages
            .iter()
            .find(|message| message.id == original_user_id)
            .filter(|message| message.role == MessageRole::User)
            .ok_or(AppCoreError::InvalidEditSourceMessage(original_user_id))?;
        let parent_id = original_user.parent_id;
        let original_attachments = original_user
            .content_blocks
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Attachment(attachment) => {
                    Some(ContentBlock::Attachment(attachment.clone()))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let mut revised_blocks = vec![ContentBlock::Text(revised_text)];
        revised_blocks.extend(original_attachments);
        revised_blocks.extend(
            additional_attachments
                .into_iter()
                .map(ContentBlock::Attachment),
        );
        self.append_message(
            conversation,
            parent_id,
            MessageRole::User,
            revised_blocks,
            None,
            None,
        )
    }

    pub fn regeneration_parent(
        &self,
        conversation: &Conversation,
        assistant_id: MessageId,
    ) -> Result<MessageId, AppCoreError> {
        let assistant = conversation
            .messages
            .iter()
            .find(|message| message.id == assistant_id)
            .filter(|message| message.role == MessageRole::Assistant)
            .ok_or(AppCoreError::InvalidRegenerationSourceMessage(assistant_id))?;
        let parent_id = assistant
            .parent_id
            .ok_or(AppCoreError::InvalidRegenerationSourceMessage(assistant_id))?;
        let parent = conversation
            .messages
            .iter()
            .find(|message| message.id == parent_id)
            .filter(|message| message.role == MessageRole::User)
            .ok_or(AppCoreError::InvalidRegenerationSourceMessage(assistant_id))?;
        Ok(parent.id)
    }

    pub fn update_message_content(
        &mut self,
        conversation: &mut Conversation,
        message_id: MessageId,
        content_blocks: Vec<ContentBlock>,
        updated_at_ms: i64,
    ) -> Result<(), AppCoreError> {
        let conversation_id = conversation.id;
        let updated_at_ms = conversation.updated_at_ms.max(updated_at_ms);
        let policy = conversation.sync_policy;
        let backend = if policy == SyncPolicy::Synced {
            Some(
                conversation
                    .sync_instance_id
                    .as_deref()
                    .ok_or(AppCoreError::SyncInstanceRequired)?,
            )
        } else {
            None
        };
        let message = conversation
            .messages
            .iter_mut()
            .find(|message| message.id == message_id)
            .ok_or(StorageError::MessageNotFound {
                conversation_id,
                message_id,
            })?;
        match policy {
            SyncPolicy::LocalOnly => self.repository.update_message_content(
                conversation_id,
                message_id,
                content_blocks.clone(),
                updated_at_ms,
            )?,
            SyncPolicy::Synced => {
                self.repository.update_message_content_and_enqueue_sync(
                    conversation_id,
                    message_id,
                    content_blocks.clone(),
                    backend.ok_or(AppCoreError::SyncInstanceRequired)?,
                    updated_at_ms,
                )?;
            }
            SyncPolicy::Temporary => {}
        }
        message.content_blocks = content_blocks;
        conversation.updated_at_ms = updated_at_ms;
        if policy == SyncPolicy::Temporary {
            self.save_conversation_by_policy(conversation)
        } else {
            Ok(())
        }
    }

    pub fn start_generation(
        &mut self,
        conversation: &mut Conversation,
        assistant_id: MessageId,
        route: GenerationRoute,
        owner: &str,
    ) -> Result<(), AppCoreError> {
        if owner.is_empty() {
            return Err(AppCoreError::EmptyGenerationOwner);
        }
        let Some(message) = conversation
            .messages
            .iter_mut()
            .find(|message| message.id == assistant_id)
        else {
            return Err(StorageError::MessageNotFound {
                conversation_id: conversation.id,
                message_id: assistant_id,
            }
            .into());
        };
        if message.role != MessageRole::Assistant {
            return Err(AppCoreError::InvalidGenerationTarget(assistant_id));
        }
        if message.generation_state() == Some(GenerationState::Running) {
            return Err(AppCoreError::GenerationAlreadyRunning(assistant_id));
        }
        message.set_generation_operation(route, GenerationState::Running, Some(owner));
        self.save_conversation_by_policy(conversation)
    }

    pub fn finish_generation(
        &mut self,
        conversation: &mut Conversation,
        assistant_id: MessageId,
        state: GenerationState,
    ) -> Result<(), AppCoreError> {
        if !matches!(
            state,
            GenerationState::Completed | GenerationState::Cancelled | GenerationState::Failed
        ) {
            return Err(AppCoreError::InvalidGenerationCompletionState(state));
        }
        let Some(message) = conversation
            .messages
            .iter_mut()
            .find(|message| message.id == assistant_id)
        else {
            return Err(StorageError::MessageNotFound {
                conversation_id: conversation.id,
                message_id: assistant_id,
            }
            .into());
        };
        if message.role != MessageRole::Assistant {
            return Err(AppCoreError::InvalidGenerationTarget(assistant_id));
        }
        if message.generation_state() != Some(GenerationState::Running) {
            return Err(AppCoreError::GenerationNotRunning(assistant_id));
        }
        message.set_generation_state(state);
        self.save_conversation_by_policy(conversation)
    }

    pub fn recover_stale_generations(
        &mut self,
        mut owner_is_alive: impl FnMut(&str) -> bool,
    ) -> Result<usize, AppCoreError> {
        let summaries = self.repository.list_conversations(usize::MAX)?;
        let mut recovered_count = 0;
        for summary in summaries {
            let Some(mut conversation) = self.repository.load_conversation(summary.id)? else {
                continue;
            };
            let mut changed = false;
            for message in &mut conversation.messages {
                if message.role != MessageRole::Assistant
                    || message.generation_state() != Some(GenerationState::Running)
                {
                    continue;
                }
                if let Some(owner) = message.generation_owner() {
                    if owner_is_alive(owner) {
                        continue;
                    }
                }
                message.set_generation_state(GenerationState::Interrupted);
                changed = true;
                recovered_count += 1;
            }
            if changed {
                self.repository.save_conversation(&conversation)?;
            }
        }
        Ok(recovered_count)
    }

    pub fn load_conversation(
        &self,
        id: ConversationId,
    ) -> Result<Option<Conversation>, AppCoreError> {
        if let Some(conversation) = temporary_conversations()
            .lock()
            .expect("temporary conversation mutex poisoned")
            .get(&id)
            .cloned()
        {
            return Ok(Some(conversation));
        }
        Ok(self.repository.load_conversation(id)?)
    }

    pub fn composer_draft(&self, id: ConversationId) -> Result<Option<String>, AppCoreError> {
        let is_temporary = temporary_conversations()
            .lock()
            .expect("temporary conversation mutex poisoned")
            .get(&id)
            .is_some_and(|conversation| conversation.sync_policy == SyncPolicy::Temporary);
        if is_temporary {
            return Ok(temporary_composer_drafts()
                .lock()
                .expect("temporary composer draft mutex poisoned")
                .get(&id)
                .cloned());
        }
        Ok(self.repository.load_composer_draft(id)?)
    }

    pub fn save_composer_draft(
        &mut self,
        id: ConversationId,
        text: &str,
    ) -> Result<(), AppCoreError> {
        let conversation = self
            .load_conversation(id)?
            .ok_or(AppCoreError::ConversationNotFound(id))?;
        if conversation.sync_policy == SyncPolicy::Temporary {
            temporary_composer_drafts()
                .lock()
                .expect("temporary composer draft mutex poisoned")
                .insert(id, text.to_owned());
        } else if text.is_empty() {
            self.repository.clear_composer_draft(id)?;
        } else {
            self.repository.save_composer_draft(id, text)?;
        }
        Ok(())
    }

    pub fn clear_composer_draft(&mut self, id: ConversationId) -> Result<(), AppCoreError> {
        temporary_composer_drafts()
            .lock()
            .expect("temporary composer draft mutex poisoned")
            .remove(&id);
        self.repository.clear_composer_draft(id)?;
        Ok(())
    }

    fn save_conversation_by_policy(
        &mut self,
        conversation: &Conversation,
    ) -> Result<(), AppCoreError> {
        match conversation.sync_policy {
            SyncPolicy::LocalOnly => self.repository.save_conversation(conversation)?,
            SyncPolicy::Synced => {
                let backend = conversation
                    .sync_instance_id
                    .as_deref()
                    .ok_or(AppCoreError::SyncInstanceRequired)?;
                self.repository.save_conversation_and_enqueue_sync(
                    conversation,
                    backend,
                    now_ms(),
                )?;
            }
            SyncPolicy::Temporary => {
                temporary_conversations()
                    .lock()
                    .expect("temporary conversation mutex poisoned")
                    .insert(conversation.id, conversation.clone());
            }
        }
        Ok(())
    }

    pub fn set_conversation_sync_policy(
        &mut self,
        conversation_id: ConversationId,
        policy: SyncPolicy,
        instance_id: Option<Uuid>,
    ) -> Result<Conversation, AppCoreError> {
        let mut conversation = self
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        match policy {
            SyncPolicy::Temporary => {
                conversation.sync_policy = SyncPolicy::Temporary;
                conversation.sync_instance_id = None;
                if !temporary_conversations()
                    .lock()
                    .expect("temporary conversation mutex poisoned")
                    .contains_key(&conversation_id)
                {
                    self.repository.delete_conversation(conversation_id)?;
                }
                temporary_conversations()
                    .lock()
                    .expect("temporary conversation mutex poisoned")
                    .insert(conversation_id, conversation.clone());
            }
            SyncPolicy::LocalOnly => {
                conversation.sync_policy = SyncPolicy::LocalOnly;
                conversation.sync_instance_id = None;
                self.repository.save_conversation(&conversation)?;
                temporary_conversations()
                    .lock()
                    .expect("temporary conversation mutex poisoned")
                    .remove(&conversation_id);
                temporary_composer_drafts()
                    .lock()
                    .expect("temporary composer draft mutex poisoned")
                    .remove(&conversation_id);
            }
            SyncPolicy::Synced => {
                let instance_id = instance_id.ok_or(AppCoreError::SyncInstanceRequired)?;
                self.repository
                    .load_openwebui_instance(instance_id)?
                    .ok_or(AppCoreError::OpenWebUiInstanceNotFound(instance_id))?;
                let backend = instance_id.to_string();
                conversation.sync_policy = SyncPolicy::Synced;
                conversation.sync_instance_id = Some(backend.clone());
                self.repository.save_conversation_and_enqueue_sync(
                    &conversation,
                    &backend,
                    now_ms(),
                )?;
                temporary_conversations()
                    .lock()
                    .expect("temporary conversation mutex poisoned")
                    .remove(&conversation_id);
                temporary_composer_drafts()
                    .lock()
                    .expect("temporary composer draft mutex poisoned")
                    .remove(&conversation_id);
            }
        }
        Ok(conversation)
    }

    pub fn navigate_active_branch(
        &mut self,
        conversation_id: ConversationId,
        direction: i32,
    ) -> Result<Option<(Conversation, BranchNavigationState)>, AppCoreError> {
        let mut conversation = self
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        let Some(position) = conversation.step_active_branch(direction) else {
            return Ok(None);
        };
        self.save_conversation_by_policy(&conversation)?;
        Ok(Some((conversation, position)))
    }

    pub fn navigate_branch_at_index(
        &mut self,
        conversation_id: ConversationId,
        message_index: usize,
        direction: i32,
    ) -> Result<Option<(Conversation, BranchNavigationState)>, AppCoreError> {
        let mut conversation = self
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        let mut branch = Vec::new();
        let mut current = conversation.active_message_id;
        let mut visited = HashSet::new();
        while let Some(message_id) = current {
            if !visited.insert(message_id) {
                break;
            }
            let Some(message) = conversation
                .messages
                .iter()
                .find(|item| item.id == message_id)
            else {
                break;
            };
            branch.push(message_id);
            current = message.parent_id;
        }
        branch.reverse();
        let Some(focused_message_id) = branch.get(message_index).copied() else {
            return Ok(None);
        };
        let Some(position) = conversation.step_branch_at_message(focused_message_id, direction)
        else {
            return Ok(None);
        };
        self.save_conversation_by_policy(&conversation)?;
        Ok(Some((conversation, position)))
    }

    pub fn can_navigate_branch_at_index(
        &self,
        conversation_id: ConversationId,
        message_index: usize,
        direction: i32,
    ) -> Result<bool, AppCoreError> {
        if !matches!(direction, -1 | 1) {
            return Ok(false);
        }
        let Some(conversation) = self.load_conversation(conversation_id)? else {
            return Ok(false);
        };
        let mut branch = Vec::new();
        let mut current = conversation.active_message_id;
        let mut visited = HashSet::new();
        while let Some(message_id) = current {
            if !visited.insert(message_id) {
                break;
            }
            let Some(message) = conversation
                .messages
                .iter()
                .find(|item| item.id == message_id)
            else {
                break;
            };
            branch.push(message_id);
            current = message.parent_id;
        }
        branch.reverse();
        let Some(message_id) = branch.get(message_index).copied() else {
            return Ok(false);
        };
        Ok(conversation.can_step_branch_at_message(message_id, direction))
    }

    pub fn list_sync_items(
        &self,
        instance_id: Uuid,
        conversation_id: ConversationId,
    ) -> Result<Vec<SyncQueueItem>, AppCoreError> {
        Ok(self.repository.list_sync_items_for_object(
            &instance_id.to_string(),
            SyncObjectType::Conversation,
            &conversation_id.to_string(),
        )?)
    }

    pub fn list_conversations(
        &self,
        limit: usize,
    ) -> Result<Vec<ConversationSummary>, AppCoreError> {
        let mut summaries = self
            .repository
            .list_conversations(limit.saturating_add(1_000))?;
        summaries.extend(
            temporary_conversations()
                .lock()
                .expect("temporary conversation mutex poisoned")
                .values()
                .map(|conversation| ConversationSummary {
                    id: conversation.id,
                    title: conversation.title.clone(),
                    updated_at_ms: conversation.updated_at_ms,
                    sync_policy: SyncPolicy::Temporary,
                    sync_instance_id: None,
                }),
        );
        summaries.sort_by(|left, right| {
            right
                .updated_at_ms
                .cmp(&left.updated_at_ms)
                .then_with(|| right.id.to_string().cmp(&left.id.to_string()))
        });
        summaries.truncate(limit);
        Ok(summaries)
    }

    pub fn list_conversations_excluding(
        &mut self,
        limit: usize,
        excluded_ids: &[ConversationId],
    ) -> Result<Vec<ConversationSummary>, AppCoreError> {
        let excluded = excluded_ids.iter().copied().collect::<HashSet<_>>();
        let mut summaries = self
            .repository
            .list_conversations_excluding(limit, excluded_ids)?;
        summaries.extend(
            temporary_conversations()
                .lock()
                .expect("temporary conversation mutex poisoned")
                .values()
                .filter(|conversation| !excluded.contains(&conversation.id))
                .map(|conversation| ConversationSummary {
                    id: conversation.id,
                    title: conversation.title.clone(),
                    updated_at_ms: conversation.updated_at_ms,
                    sync_policy: SyncPolicy::Temporary,
                    sync_instance_id: None,
                }),
        );
        summaries.sort_by(|left, right| {
            right
                .updated_at_ms
                .cmp(&left.updated_at_ms)
                .then_with(|| right.id.to_string().cmp(&left.id.to_string()))
        });
        summaries.truncate(limit);
        Ok(summaries)
    }

    pub fn search_conversations(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<ConversationSearchResult>, AppCoreError> {
        let mut results = self
            .repository
            .search_conversations(query, limit.saturating_add(100))?;
        let terms = query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let temporary = temporary_conversations()
            .lock()
            .expect("temporary conversation mutex poisoned");
        for conversation in temporary.values() {
            let title_matches = terms
                .iter()
                .all(|term| conversation.title.to_lowercase().contains(term));
            if title_matches {
                results.push(ConversationSearchResult {
                    conversation_id: conversation.id,
                    title: conversation.title.clone(),
                    updated_at_ms: conversation.updated_at_ms,
                    message_id: None,
                    excerpt: conversation.title.clone(),
                });
            }
            for message in &conversation.messages {
                let excerpt = searchable_blocks(&message.content_blocks);
                let content = excerpt.to_lowercase();
                if terms.iter().all(|term| content.contains(term)) {
                    results.push(ConversationSearchResult {
                        conversation_id: conversation.id,
                        title: conversation.title.clone(),
                        updated_at_ms: conversation.updated_at_ms,
                        message_id: Some(message.id),
                        excerpt: excerpt.chars().take(160).collect(),
                    });
                }
            }
        }
        results.sort_by_key(|result| std::cmp::Reverse(result.updated_at_ms));
        results.truncate(limit);
        Ok(results)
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

    pub fn save_openwebui_instance(
        &mut self,
        name: impl Into<String>,
        base_url: impl Into<String>,
        auth: OpenWebUiAuth,
    ) -> Result<OpenWebUiInstance, AppCoreError> {
        let name = name.into();
        let base_url = base_url.into();
        let (auth_mode, email, secret) = match auth {
            OpenWebUiAuth::ApiKey(secret) => (OpenWebUiAuthMode::ApiKey, None, secret),
            OpenWebUiAuth::Password { email, password } => {
                (OpenWebUiAuthMode::Password, Some(email), password)
            }
        };
        OpenWebUiClient::new(
            &base_url,
            match auth_mode {
                OpenWebUiAuthMode::ApiKey => {
                    OpenWebUiAuth::ApiKey(SecretValue::new(secret.expose_secret()))
                }
                OpenWebUiAuthMode::Password => OpenWebUiAuth::Password {
                    email: email.clone().unwrap_or_default(),
                    password: SecretValue::new(secret.expose_secret()),
                },
            },
        )?;

        let existing = self
            .repository
            .list_openwebui_instances()?
            .into_iter()
            .find(|instance| instance.base_url == base_url);
        let old_credential_id = existing.as_ref().map(|instance| instance.credential_id);
        let credential_id = CredentialId::new();
        self.secret_store.store(credential_id, &secret)?;
        let now = now_ms();
        let instance = OpenWebUiInstance {
            id: existing
                .as_ref()
                .map_or_else(Uuid::new_v4, |instance| instance.id),
            name,
            base_url,
            email,
            auth_mode,
            credential_id,
            server_version: existing
                .as_ref()
                .and_then(|instance| instance.server_version.clone()),
            web_search: existing.as_ref().and_then(|instance| instance.web_search),
            websocket: existing.as_ref().and_then(|instance| instance.websocket),
            model_ids: existing
                .as_ref()
                .map_or_else(Vec::new, |instance| instance.model_ids.clone()),
            created_at_ms: existing
                .as_ref()
                .map_or(now, |instance| instance.created_at_ms),
            updated_at_ms: now,
        };
        if let Err(storage_error) = self.repository.save_openwebui_instance(&instance) {
            if let Err(cleanup_error) = self.secret_store.delete(credential_id) {
                return Err(AppCoreError::OpenWebUiInstanceSaveRollback {
                    storage_error,
                    cleanup_error,
                });
            }
            return Err(storage_error.into());
        }
        if let Some(old_credential_id) = old_credential_id {
            if old_credential_id != credential_id {
                self.secret_store
                    .delete(old_credential_id)
                    .map_err(AppCoreError::OpenWebUiCredentialCleanup)?;
            }
        }
        Ok(instance)
    }

    pub fn load_openwebui_instance(
        &self,
        id: Uuid,
    ) -> Result<Option<OpenWebUiInstance>, AppCoreError> {
        Ok(self.repository.load_openwebui_instance(id)?)
    }

    pub fn list_openwebui_instances(&self) -> Result<Vec<OpenWebUiInstance>, AppCoreError> {
        Ok(self.repository.list_openwebui_instances()?)
    }

    pub async fn discover_openwebui_capabilities(
        &mut self,
        id: Uuid,
    ) -> Result<OpenWebUiCapabilities, AppCoreError> {
        let mut instance = self
            .repository
            .load_openwebui_instance(id)?
            .ok_or(AppCoreError::OpenWebUiInstanceNotFound(id))?;
        let credential = self
            .secret_store
            .retrieve(instance.credential_id)?
            .ok_or(AppCoreError::MissingCredential(instance.credential_id))?;
        let auth = match instance.auth_mode {
            OpenWebUiAuthMode::ApiKey => OpenWebUiAuth::ApiKey(credential),
            OpenWebUiAuthMode::Password => OpenWebUiAuth::Password {
                email: instance.email.clone().unwrap_or_default(),
                password: credential,
            },
        };
        let capabilities = OpenWebUiClient::new(&instance.base_url, auth)?
            .discover_capabilities()
            .await?;
        instance.server_version = capabilities.version.clone();
        instance.web_search = capabilities.web_search;
        instance.websocket = capabilities.websocket;
        instance.model_ids = capabilities
            .models
            .iter()
            .map(|model| model.id.clone())
            .collect();
        instance.updated_at_ms = now_ms();
        self.repository.save_openwebui_instance(&instance)?;
        Ok(capabilities)
    }

    pub async fn import_openwebui_chat(
        &mut self,
        instance_id: Uuid,
        remote_chat_id: &str,
    ) -> Result<Conversation, AppCoreError> {
        let instance = self
            .repository
            .load_openwebui_instance(instance_id)?
            .ok_or(AppCoreError::OpenWebUiInstanceNotFound(instance_id))?;
        let client = self.openwebui_client_for_instance(&instance)?;
        let remote_chat = client.get_chat(remote_chat_id).await?;
        let existing = self
            .repository
            .load_conversation_by_remote_mapping(&instance_id.to_string(), remote_chat_id)?;
        let conversation = from_openwebui_chat(&remote_chat, &instance_id.to_string(), existing)?;
        self.repository.save_conversation(&conversation)?;
        self.repository.save_sync_base(
            &instance_id.to_string(),
            conversation.id,
            &remote_chat.to_string(),
            now_ms(),
        )?;
        Ok(conversation)
    }

    pub async fn reconcile_openwebui_chats(
        &mut self,
        instance_id: Uuid,
    ) -> Result<Vec<Conversation>, AppCoreError> {
        self.reconcile_openwebui_chats_scoped(instance_id, None)
            .await
    }

    /// Reconcile one already-mapped conversation without enumerating remote history.
    ///
    /// This updates task status, imports a completed remote response, and applies the
    /// same conflict/base checks as full history reconciliation. It does not discover
    /// other chats or classify a missing remote chat as a deletion.
    pub async fn reconcile_openwebui_chat(
        &mut self,
        instance_id: Uuid,
        conversation_id: ConversationId,
    ) -> Result<Conversation, AppCoreError> {
        self.reconcile_openwebui_chats_scoped(instance_id, Some(conversation_id))
            .await?;
        self.repository
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))
    }

    async fn reconcile_openwebui_chats_scoped(
        &mut self,
        instance_id: Uuid,
        target_conversation: Option<ConversationId>,
    ) -> Result<Vec<Conversation>, AppCoreError> {
        let mut run = self
            .begin_openwebui_reconcile(instance_id, target_conversation)
            .await?;
        while !run.is_fetch_complete() {
            self.reconcile_openwebui_chat_batch(&mut run, usize::MAX)
                .await?;
        }
        self.finish_openwebui_reconcile(run).await
    }

    /// Start an incremental reconciliation: lists remote chats (cheap metadata only).
    pub async fn begin_openwebui_reconcile(
        &self,
        instance_id: Uuid,
        target_conversation: Option<ConversationId>,
    ) -> Result<OpenWebUiReconcileRun, AppCoreError> {
        let list_started = Instant::now();
        let instance = self
            .repository
            .load_openwebui_instance(instance_id)?
            .ok_or(AppCoreError::OpenWebUiInstanceNotFound(instance_id))?;
        let client = self.openwebui_client_for_instance(&instance)?;
        let instance_key = instance_id.to_string();
        let mut listed_updated_at = HashMap::new();
        let remote_chat_ids = if let Some(conversation_id) = target_conversation.as_ref() {
            let conversation = self
                .repository
                .load_conversation(*conversation_id)?
                .ok_or(AppCoreError::ConversationNotFound(*conversation_id))?;
            if conversation.sync_policy != SyncPolicy::Synced
                || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
            {
                return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
            }
            let remote_chat_id = conversation
                .remote_mappings
                .get(&instance_key)
                .ok_or(AppCoreError::OpenWebUiChatNotSynchronized)?;
            vec![remote_chat_id.clone()]
        } else {
            let chats = client.list_chats().await?;
            for chat in &chats {
                if let (Some(id), Some(updated_at)) = (
                    chat.get("id").and_then(Value::as_str),
                    chat.get("updated_at").and_then(Value::as_i64),
                ) {
                    listed_updated_at.insert(id.to_owned(), updated_at);
                }
            }
            chats
                .iter()
                .map(|chat| {
                    chat.get("id")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .ok_or(owuichy_openwebui_protocol::OpenWebUiError::MissingRemoteChatId)
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        let remote_chat_id_set = remote_chat_ids.iter().cloned().collect::<HashSet<_>>();
        Ok(OpenWebUiReconcileRun {
            instance_id,
            instance_key,
            client,
            target_conversation,
            remote_chat_ids,
            remote_chat_id_set,
            listed_updated_at,
            next: 0,
            skipped_unchanged: 0,
            reconciled: Vec::new(),
            list_duration: list_started.elapsed(),
        })
    }

    /// Reconcile up to `max_chats` further remote chats, then return so callers can
    /// interleave other work (for example uploading local changes).
    pub async fn reconcile_openwebui_chat_batch(
        &mut self,
        run: &mut OpenWebUiReconcileRun,
        max_chats: usize,
    ) -> Result<(), AppCoreError> {
        let end = run
            .remote_chat_ids
            .len()
            .min(run.next.saturating_add(max_chats));
        let remote_chat_ids = run.remote_chat_ids[run.next..end].to_vec();
        let instance_id = run.instance_id;
        let instance_key = run.instance_key.clone();
        let target_conversation = run.target_conversation;
        let client = &run.client;
        let listed_updated_at = &run.listed_updated_at;
        let mut reconciled = std::mem::take(&mut run.reconciled);
        let mut skipped = 0usize;
        for remote_chat_id in remote_chat_ids {
            let existing = self
                .repository
                .load_conversation_by_remote_mapping(&instance_key, &remote_chat_id)?;
            if let Some(mut conversation) = existing {
                if conversation.sync_policy != SyncPolicy::Synced
                    || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
                {
                    continue;
                }
                let has_interrupted_openwebui_generation =
                    conversation.messages.iter().any(|message| {
                        message.role == MessageRole::Assistant
                            && message.generation_route() == Some(GenerationRoute::OpenWebUi)
                            && matches!(
                                message.generation_state(),
                                Some(GenerationState::Interrupted | GenerationState::Failed)
                            )
                    });
                let mut task_status_changed = false;
                let mut task_status_inactive = false;
                if has_interrupted_openwebui_generation {
                    let previous_task_statuses = conversation
                        .messages
                        .iter()
                        .filter(|message| {
                            message.role == MessageRole::Assistant
                                && message.generation_route() == Some(GenerationRoute::OpenWebUi)
                                && matches!(
                                    message.generation_state(),
                                    Some(GenerationState::Interrupted | GenerationState::Failed)
                                )
                        })
                        .map(|message| {
                            (
                                message.id,
                                message
                                    .metadata
                                    .get("generation.remote_task_status")
                                    .cloned(),
                            )
                        })
                        .collect::<HashMap<_, _>>();
                    conversation = self
                        .reconcile_openwebui_generation_tasks(instance_id, conversation.id)
                        .await?;
                    let recoverable_messages = conversation.messages.iter().filter(|message| {
                        message.role == MessageRole::Assistant
                            && message.generation_route() == Some(GenerationRoute::OpenWebUi)
                            && matches!(
                                message.generation_state(),
                                Some(GenerationState::Interrupted | GenerationState::Failed)
                            )
                    });
                    task_status_changed = recoverable_messages.clone().any(|message| {
                        previous_task_statuses.get(&message.id).cloned().flatten()
                            != message
                                .metadata
                                .get("generation.remote_task_status")
                                .cloned()
                    });
                    task_status_inactive = recoverable_messages.clone().all(|message| {
                        message
                            .metadata
                            .get("generation.remote_task_status")
                            .map(String::as_str)
                            == Some("inactive")
                    });
                    if conversation.messages.iter().any(|message| {
                        message.role == MessageRole::Assistant
                            && message.generation_route() == Some(GenerationRoute::OpenWebUi)
                            && matches!(
                                message.generation_state(),
                                Some(GenerationState::Interrupted | GenerationState::Failed)
                            )
                            && message
                                .metadata
                                .get("generation.remote_task_status")
                                .map(String::as_str)
                                == Some("active")
                    }) {
                        reconciled.push(conversation);
                        continue;
                    }
                }
                if !has_interrupted_openwebui_generation && target_conversation.is_none() {
                    // The chat list already carries `updated_at`; if it matches the stored
                    // sync base (and the base was observed safely after that second), the
                    // remote is unchanged and the full chat fetch can be skipped.
                    if let Some(listed) = listed_updated_at.get(&remote_chat_id) {
                        if let Some((base_json, observed_at_ms)) = self
                            .repository
                            .load_sync_base(&instance_key, conversation.id)?
                        {
                            let base_updated_at = serde_json::from_str::<Value>(&base_json)
                                .ok()
                                .and_then(|base| base.get("updated_at").and_then(Value::as_i64));
                            if base_updated_at == Some(*listed)
                                && observed_at_ms / 1000 > listed.saturating_add(1)
                            {
                                if self.repository.clear_incoming_remote_deletion(
                                    &instance_key,
                                    conversation.id,
                                )? {
                                    reconciled.push(conversation);
                                }
                                skipped += 1;
                                continue;
                            }
                        }
                    }
                }
                let original_updated_at_ms = conversation.updated_at_ms;
                let original_queue_generation = self
                    .openwebui_sync_status(instance_id, conversation.id)?
                    .map(|item| item.generation);
                let remote_chat = client.get_chat(&remote_chat_id).await?;
                let Some(conversation) = self.repository.load_conversation(conversation.id)? else {
                    continue;
                };
                if conversation.sync_policy != SyncPolicy::Synced
                    || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
                    || conversation
                        .remote_mappings
                        .get(&instance_key)
                        .map(String::as_str)
                        != Some(remote_chat_id.as_str())
                {
                    continue;
                }
                let incoming_deletion = self
                    .repository
                    .load_incoming_remote_deletion(&instance_key, conversation.id)?;
                let Some((base_json, observed_at_ms)) = self
                    .repository
                    .load_sync_base(&instance_key, conversation.id)?
                else {
                    if incoming_deletion.is_some() {
                        self.repository
                            .clear_incoming_remote_deletion_and_enqueue_sync(
                                &instance_key,
                                conversation.id,
                                now_ms(),
                            )?;
                    } else if self
                        .openwebui_sync_status(instance_id, conversation.id)?
                        .is_none_or(|item| item.state != SyncQueueState::Conflict)
                    {
                        self.repository.enqueue_sync(
                            &instance_key,
                            SyncObjectType::Conversation,
                            &conversation.id.to_string(),
                            SyncOperation::Upsert,
                            now_ms(),
                        )?;
                    }
                    reconciled.push(conversation);
                    continue;
                };
                let base: Value = serde_json::from_str(&base_json)?;
                if remote_chat == base {
                    let deletion_cleared = self
                        .repository
                        .clear_incoming_remote_deletion(&instance_key, conversation.id)?;
                    if task_status_changed || deletion_cleared {
                        reconciled.push(conversation);
                    }
                    continue;
                }
                if conversation
                    .messages
                    .iter()
                    .any(|message| message.generation_state() == Some(GenerationState::Running))
                {
                    continue;
                }
                let current_queue_item =
                    self.openwebui_sync_status(instance_id, conversation.id)?;
                let queued_state = current_queue_item.as_ref().map(|item| item.state);
                let deletion_conflict = incoming_deletion.is_some()
                    && current_queue_item.as_ref().is_some_and(|item| {
                        item.state == SyncQueueState::Conflict
                            && item.last_error.as_deref() == Some(INCOMING_REMOTE_DELETION_CONFLICT)
                    });
                let current_queue_generation = current_queue_item.map(|item| item.generation);
                let local_changes_pending = conversation.updated_at_ms != original_updated_at_ms
                    || current_queue_generation != original_queue_generation
                    || (conversation.updated_at_ms > observed_at_ms && !task_status_inactive)
                    || (queued_state.is_some_and(|state| state != SyncQueueState::Completed)
                        && !deletion_conflict);
                if local_changes_pending {
                    if incoming_deletion.is_some() {
                        self.repository
                            .clear_incoming_remote_deletion_and_enqueue_sync(
                                &instance_key,
                                conversation.id,
                                now_ms(),
                            )?;
                    } else {
                        self.repository
                            .clear_incoming_remote_deletion(&instance_key, conversation.id)?;
                    }
                    if incoming_deletion.is_none() && queued_state != Some(SyncQueueState::Conflict)
                    {
                        self.repository.enqueue_sync(
                            &instance_key,
                            SyncObjectType::Conversation,
                            &conversation.id.to_string(),
                            SyncOperation::Upsert,
                            now_ms(),
                        )?;
                    }
                    reconciled.push(conversation);
                    continue;
                }
                let mut updated =
                    from_openwebui_chat(&remote_chat, &instance_key, Some(conversation))?;
                if task_status_inactive {
                    for message in &mut updated.messages {
                        if message.role == MessageRole::Assistant
                            && message.generation_route() == Some(GenerationRoute::OpenWebUi)
                            && matches!(
                                message.generation_state(),
                                Some(GenerationState::Interrupted | GenerationState::Failed)
                            )
                            && message
                                .metadata
                                .get("openwebui.incomplete")
                                .map(String::as_str)
                                == Some("false")
                        {
                            message.set_generation_state(GenerationState::Completed);
                            message.metadata.remove("generation.remote_task_status");
                        }
                    }
                }
                self.repository.save_conversation(&updated)?;
                self.repository.save_sync_base(
                    &instance_key,
                    updated.id,
                    &remote_chat.to_string(),
                    now_ms(),
                )?;
                self.repository
                    .clear_incoming_remote_deletion(&instance_key, updated.id)?;
                reconciled.push(updated);
            } else {
                reconciled.push(
                    self.import_openwebui_chat(instance_id, &remote_chat_id)
                        .await?,
                );
            }
        }
        run.next = end;
        run.skipped_unchanged += skipped;
        run.reconciled = reconciled;
        Ok(())
    }

    /// Detect remote deletions once every listed chat has been reconciled.
    pub async fn finish_openwebui_reconcile(
        &mut self,
        run: OpenWebUiReconcileRun,
    ) -> Result<Vec<Conversation>, AppCoreError> {
        let OpenWebUiReconcileRun {
            instance_key,
            client,
            target_conversation,
            remote_chat_id_set,
            mut reconciled,
            ..
        } = run;
        let conversation_ids = match target_conversation {
            Some(conversation_id) => vec![conversation_id],
            None => self
                .repository
                .list_synced_conversation_ids_for_instance(&instance_key)?,
        };
        for conversation_id in conversation_ids {
            let Some(conversation) = self.repository.load_conversation(conversation_id)? else {
                continue;
            };
            if conversation.sync_policy != SyncPolicy::Synced
                || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
            {
                continue;
            }
            let Some(remote_chat_id) = conversation.remote_mappings.get(&instance_key) else {
                continue;
            };
            if remote_chat_id_set.contains(remote_chat_id) {
                continue;
            }
            let remote_chat_exists = client.get_chat_if_exists(remote_chat_id).await?.is_some();
            let Some(current) = self.repository.load_conversation(conversation_id)? else {
                continue;
            };
            if current.sync_policy != SyncPolicy::Synced
                || current.sync_instance_id.as_deref() != Some(instance_key.as_str())
                || current
                    .remote_mappings
                    .get(&instance_key)
                    .map(String::as_str)
                    != Some(remote_chat_id.as_str())
            {
                continue;
            }
            if remote_chat_exists {
                if self
                    .repository
                    .clear_incoming_remote_deletion(&instance_key, conversation_id)?
                {
                    reconciled.push(current);
                }
                continue;
            }
            let existing_deletion = self
                .repository
                .load_incoming_remote_deletion(&instance_key, conversation_id)?;
            if existing_deletion
                .as_ref()
                .is_none_or(|deletion| deletion.remote_chat_id != *remote_chat_id)
            {
                self.repository.record_incoming_remote_deletion(
                    &instance_key,
                    conversation_id,
                    remote_chat_id,
                    now_ms(),
                )?;
            }
            reconciled.push(current);
        }
        Ok(reconciled)
    }

    pub async fn refresh_openwebui_conversation_title(
        &mut self,
        instance_id: Uuid,
        conversation_id: ConversationId,
    ) -> Result<Option<String>, AppCoreError> {
        let instance_key = instance_id.to_string();
        let conversation = self
            .repository
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        if conversation.title != "New conversation" {
            return Ok(None);
        }
        if conversation.sync_policy != SyncPolicy::Synced
            || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
        {
            return Ok(None);
        }
        let Some(remote_chat_id) = conversation.remote_mappings.get(&instance_key) else {
            return Ok(None);
        };
        let instance = self
            .repository
            .load_openwebui_instance(instance_id)?
            .ok_or(AppCoreError::OpenWebUiInstanceNotFound(instance_id))?;
        let client = self.openwebui_client_for_instance(&instance)?;
        let remote_chat = match tokio::time::timeout(
            std::time::Duration::from_secs(5),
            client.get_chat(remote_chat_id),
        )
        .await
        {
            Ok(result) => result?,
            Err(_) => return Ok(None),
        };
        let Some(title) = openwebui_chat_title(&remote_chat) else {
            return Ok(None);
        };
        if title != conversation.title {
            if let Some((base_json, base_observed_at_ms)) = self
                .repository
                .load_sync_base(&instance_key, conversation_id)?
            {
                let mut title_updated_base: Value = serde_json::from_str(&base_json)?;
                let updated_title_slot = if title_updated_base
                    .get("title")
                    .and_then(Value::as_str)
                    .is_some_and(|saved_title| !saved_title.trim().is_empty())
                {
                    title_updated_base.get_mut("title")
                } else {
                    title_updated_base
                        .get_mut("chat")
                        .and_then(|chat| chat.get_mut("title"))
                };
                if let Some(updated_title_slot) = updated_title_slot {
                    *updated_title_slot = Value::String(title.to_owned());
                    if title_updated_base == remote_chat {
                        let title_updated_base_json = title_updated_base.to_string();
                        if !self
                            .repository
                            .update_conversation_title_and_sync_base_if_current(
                                conversation_id,
                                &instance_key,
                                &conversation.title,
                                title,
                                (&base_json, base_observed_at_ms),
                                (&title_updated_base_json, now_ms()),
                            )?
                        {
                            return Ok(None);
                        }
                        return Ok(Some(title.to_owned()));
                    }
                }
            }
            if !self.repository.update_conversation_title_if_current(
                conversation_id,
                &conversation.title,
                title,
            )? {
                return Ok(None);
            }
        }
        Ok(Some(title.to_owned()))
    }

    pub fn load_conversation_by_remote_mapping(
        &self,
        instance_id: Uuid,
        remote_chat_id: &str,
    ) -> Result<Option<Conversation>, AppCoreError> {
        Ok(self
            .repository
            .load_conversation_by_remote_mapping(&instance_id.to_string(), remote_chat_id)?)
    }

    pub fn incoming_remote_deletion(
        &self,
        instance_id: Uuid,
        conversation_id: ConversationId,
    ) -> Result<Option<IncomingRemoteDeletion>, AppCoreError> {
        Ok(self
            .repository
            .load_incoming_remote_deletion(&instance_id.to_string(), conversation_id)?)
    }

    pub fn restore_remote_deleted_conversation(
        &mut self,
        instance_id: Uuid,
        conversation_id: ConversationId,
    ) -> Result<Conversation, AppCoreError> {
        let backend = instance_id.to_string();
        let deletion = self
            .repository
            .load_incoming_remote_deletion(&backend, conversation_id)?
            .ok_or(AppCoreError::RemoteDeletionNotFound)?;
        let mut conversation = self
            .repository
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        if conversation.sync_policy != SyncPolicy::Synced
            || conversation.sync_instance_id.as_deref() != Some(backend.as_str())
            || conversation
                .remote_mappings
                .get(&backend)
                .map(String::as_str)
                != Some(deletion.remote_chat_id.as_str())
        {
            return Err(AppCoreError::RemoteDeletionNotFound);
        }
        conversation.sync_policy = SyncPolicy::LocalOnly;
        conversation.sync_instance_id = None;
        conversation.remote_mappings.remove(&backend);
        for message in &mut conversation.messages {
            message.remote_mappings.remove(&backend);
        }
        conversation.updated_at_ms = conversation.updated_at_ms.max(now_ms());
        self.repository
            .restore_remote_deleted_conversation(&conversation, &backend)?;
        Ok(conversation)
    }

    /// Deletes a conversation for good.
    ///
    /// A synced chat is deleted on Open WebUI first (a chat that is already gone
    /// counts as deleted). Removing only the local copy would not stick: the next
    /// reconcile imports every remote chat it does not know. If the remote delete
    /// fails, the local conversation is left untouched and the error is returned.
    /// Chats that are local-only, temporary, never uploaded, already confirmed
    /// deleted remotely, or bound to an instance that no longer exists are
    /// removed locally without contacting a server.
    pub async fn delete_conversation(
        &mut self,
        conversation_id: ConversationId,
    ) -> Result<(), AppCoreError> {
        let conversation = self
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        if let Some((instance_key, instance_id)) = conversation
            .sync_instance_id
            .as_deref()
            .filter(|_| conversation.sync_policy == SyncPolicy::Synced)
            .and_then(|key| Some((key.to_owned(), Uuid::parse_str(key).ok()?)))
        {
            let remote_chat_id = conversation.remote_mappings.get(&instance_key).cloned();
            let already_deleted_remotely = self
                .repository
                .load_incoming_remote_deletion(&instance_key, conversation_id)?
                .is_some();
            if let (Some(remote_chat_id), false) = (remote_chat_id, already_deleted_remotely) {
                if let Some(instance) = self.repository.load_openwebui_instance(instance_id)? {
                    let client = self.openwebui_client_for_instance(&instance)?;
                    match client.delete_chat(&remote_chat_id).await {
                        Ok(()) | Err(OpenWebUiError::HttpStatus { status: 404, .. }) => {}
                        Err(error) => return Err(error.into()),
                    }
                }
            }
        }
        self.delete_local_conversation(conversation_id)
    }

    /// Removes the local copy only, including its sync bookkeeping and any
    /// in-memory temporary conversation or composer draft.
    pub fn delete_local_conversation(
        &mut self,
        conversation_id: ConversationId,
    ) -> Result<(), AppCoreError> {
        self.repository.delete_conversation(conversation_id)?;
        temporary_conversations()
            .lock()
            .expect("temporary conversation mutex poisoned")
            .remove(&conversation_id);
        temporary_composer_drafts()
            .lock()
            .expect("temporary composer draft mutex poisoned")
            .remove(&conversation_id);
        Ok(())
    }

    pub fn remove_remote_deleted_conversation(
        &mut self,
        instance_id: Uuid,
        conversation_id: ConversationId,
    ) -> Result<(), AppCoreError> {
        let backend = instance_id.to_string();
        let deletion = self
            .repository
            .load_incoming_remote_deletion(&backend, conversation_id)?
            .ok_or(AppCoreError::RemoteDeletionNotFound)?;
        let conversation = self
            .repository
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        if conversation.sync_policy != SyncPolicy::Synced
            || conversation.sync_instance_id.as_deref() != Some(backend.as_str())
            || conversation
                .remote_mappings
                .get(&backend)
                .map(String::as_str)
                != Some(deletion.remote_chat_id.as_str())
        {
            return Err(AppCoreError::RemoteDeletionNotFound);
        }
        self.repository.delete_conversation(conversation_id)?;
        temporary_conversations()
            .lock()
            .expect("temporary conversation mutex poisoned")
            .remove(&conversation_id);
        Ok(())
    }

    pub async fn sync_openwebui_conversation(
        &mut self,
        instance_id: Uuid,
        conversation_id: ConversationId,
    ) -> Result<Conversation, AppCoreError> {
        self.sync_openwebui_conversation_with_queue(instance_id, conversation_id, None)
            .await
    }

    async fn sync_openwebui_conversation_with_queue(
        &mut self,
        instance_id: Uuid,
        conversation_id: ConversationId,
        queue_item: Option<&SyncQueueItem>,
    ) -> Result<Conversation, AppCoreError> {
        let instance = self
            .repository
            .load_openwebui_instance(instance_id)?
            .ok_or(AppCoreError::OpenWebUiInstanceNotFound(instance_id))?;
        let mut conversation = self
            .repository
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        let instance_key = instance_id.to_string();
        if conversation.sync_policy != SyncPolicy::Synced
            || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
        {
            return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
        }
        if self
            .repository
            .load_incoming_remote_deletion(&instance_key, conversation_id)?
            .is_some()
        {
            return Err(AppCoreError::IncomingRemoteDeletionBlocksUpload);
        }
        let initial_updated_at_ms = conversation.updated_at_ms;
        let queued_status = self.openwebui_sync_status(instance_id, conversation_id)?;
        if !conversation.remote_mappings.contains_key(&instance_key) {
            if let Some(item) = &queued_status {
                if self.repository.remote_create_started(item.id)? {
                    // A direct API call is not explicit conflict resolution.
                    // Reject before credentials or network can bypass quarantine.
                    return Err(AppCoreError::AmbiguousRemoteCreate);
                }
            }
        }
        let queued_generation = queued_status.map(|item| item.generation);
        let local_to_remote = conversation
            .messages
            .iter()
            .map(|message| {
                (
                    message.id,
                    message
                        .remote_mappings
                        .get(&instance_key)
                        .cloned()
                        .unwrap_or_else(|| message.id.to_string()),
                )
            })
            .collect::<std::collections::HashMap<_, _>>();
        let mut payload = to_openwebui_chat(
            &conversation,
            conversation
                .messages
                .iter()
                .rev()
                .find_map(|message| message.model.as_deref())
                .unwrap_or_default(),
            &local_to_remote,
        )?;
        let client = self.openwebui_client_for_instance(&instance)?;
        let existing_remote_chat_id = conversation.remote_mappings.get(&instance_key).cloned();
        let mut preserved_base = None;
        if let Some(remote_chat_id) = &existing_remote_chat_id {
            let Some((base_json, _)) = self
                .repository
                .load_sync_base(&instance_key, conversation_id)?
            else {
                return Err(AppCoreError::RemoteChatDiverged);
            };
            let base: Value = serde_json::from_str(&base_json)?;
            let current_remote = client.get_chat(remote_chat_id).await?;
            if current_remote != base {
                return Err(AppCoreError::RemoteChatDiverged);
            }
            preserve_openwebui_chat_metadata(&mut payload, &base)?;
            preserved_base = Some(base);
        }
        if self
            .repository
            .load_incoming_remote_deletion(&instance_key, conversation_id)?
            .is_some()
        {
            return Err(AppCoreError::IncomingRemoteDeletionBlocksUpload);
        }
        let remote_chat_id = match conversation.remote_mappings.get(&instance_key) {
            Some(remote_chat_id) => {
                client.update_chat(remote_chat_id, &payload).await?;
                remote_chat_id.clone()
            }
            None => {
                if let Some(item) = queue_item {
                    if !self.repository.mark_remote_create_started(item)? {
                        return Err(AppCoreError::AmbiguousRemoteCreate);
                    }
                }
                let created = client
                    .create_chat(&payload)
                    .await
                    .map_err(|_| AppCoreError::AmbiguousRemoteCreate)?;
                created
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .filter(|id| !id.is_empty())
                    .ok_or(AppCoreError::AmbiguousRemoteCreate)?
                    .to_owned()
            }
        };
        if self
            .repository
            .load_incoming_remote_deletion(&instance_key, conversation_id)?
            .is_some()
        {
            return Err(AppCoreError::IncomingRemoteDeletionBlocksUpload);
        }
        let mut latest = self
            .repository
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        if latest.sync_policy != SyncPolicy::Synced
            || latest.sync_instance_id.as_deref() != Some(instance_key.as_str())
        {
            return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
        }
        latest
            .remote_mappings
            .insert(instance_key.clone(), remote_chat_id.clone());
        for message in &mut latest.messages {
            if let Some(remote_id) = local_to_remote.get(&message.id) {
                message
                    .remote_mappings
                    .insert(instance_key.clone(), remote_id.clone());
            }
        }
        conversation = latest;

        let remote_chat = client.get_chat(&remote_chat_id).await?;
        let current = self
            .repository
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        let current_generation = self
            .openwebui_sync_status(instance_id, conversation_id)?
            .map(|item| item.generation);
        if self
            .repository
            .load_incoming_remote_deletion(&instance_key, conversation_id)?
            .is_some()
        {
            return Err(AppCoreError::IncomingRemoteDeletionBlocksUpload);
        }
        if current.sync_policy != SyncPolicy::Synced
            || current.sync_instance_id.as_deref() != Some(instance_key.as_str())
        {
            return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
        }
        if current.updated_at_ms != initial_updated_at_ms || current_generation != queued_generation
        {
            return Err(AppCoreError::ConcurrentConversationEdit);
        }
        validate_openwebui_chat_readback(
            &payload,
            &remote_chat_id,
            &remote_chat,
            preserved_base.as_ref(),
        )?;
        let synchronized =
            from_openwebui_chat(&remote_chat, &instance_key, Some(conversation.clone()))?;
        let original_ids = conversation
            .messages
            .iter()
            .map(|message| message.id)
            .collect::<std::collections::HashSet<_>>();
        let synchronized_ids = synchronized
            .messages
            .iter()
            .map(|message| message.id)
            .collect::<std::collections::HashSet<_>>();
        if synchronized.messages.len() != conversation.messages.len()
            || synchronized_ids != original_ids
            || synchronized.remote_mappings.get(&instance_key) != Some(&remote_chat_id)
        {
            return Err(AppCoreError::RemoteMessageIdentityMismatch);
        }
        let current = self
            .repository
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        let current_generation = self
            .openwebui_sync_status(instance_id, conversation_id)?
            .map(|item| item.generation);
        if current.sync_policy != SyncPolicy::Synced
            || current.sync_instance_id.as_deref() != Some(instance_key.as_str())
        {
            return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
        }
        if current.updated_at_ms != conversation.updated_at_ms
            || current_generation != queued_generation
        {
            return Err(AppCoreError::ConcurrentConversationEdit);
        }
        if !self
            .repository
            .save_conversation_and_sync_base_if_not_deleted(
                &synchronized,
                &instance_key,
                &remote_chat.to_string(),
                now_ms(),
            )?
        {
            return Err(AppCoreError::IncomingRemoteDeletionBlocksUpload);
        }
        Ok(synchronized)
    }

    pub fn enqueue_openwebui_sync(
        &mut self,
        instance_id: Uuid,
        conversation_id: ConversationId,
    ) -> Result<SyncQueueItem, AppCoreError> {
        self.repository
            .load_openwebui_instance(instance_id)?
            .ok_or(AppCoreError::OpenWebUiInstanceNotFound(instance_id))?;
        let conversation = self
            .repository
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        let backend = instance_id.to_string();
        if conversation.sync_policy != SyncPolicy::Synced
            || conversation.sync_instance_id.as_deref() != Some(backend.as_str())
        {
            return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
        }
        Ok(self.repository.enqueue_sync(
            &backend,
            SyncObjectType::Conversation,
            &conversation_id.to_string(),
            SyncOperation::Upsert,
            now_ms(),
        )?)
    }

    pub fn openwebui_sync_status(
        &self,
        instance_id: Uuid,
        conversation_id: ConversationId,
    ) -> Result<Option<SyncQueueItem>, AppCoreError> {
        Ok(self
            .repository
            .list_sync_items_for_object(
                &instance_id.to_string(),
                SyncObjectType::Conversation,
                &conversation_id.to_string(),
            )?
            .into_iter()
            .last())
    }

    pub async fn stop_openwebui_chat_task(
        &self,
        instance_id: Uuid,
        conversation_id: ConversationId,
    ) -> Result<bool, AppCoreError> {
        let conversation = self
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        let instance_key = instance_id.to_string();
        if conversation.sync_policy != SyncPolicy::Synced
            || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
        {
            return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
        }
        let instance = self
            .repository
            .load_openwebui_instance(instance_id)?
            .ok_or(AppCoreError::OpenWebUiInstanceNotFound(instance_id))?;
        let remote_chat_id = conversation
            .remote_mappings
            .get(&instance_key)
            .ok_or(AppCoreError::OpenWebUiChatNotSynchronized)?;
        let client = self.openwebui_client_for_instance(&instance)?;
        let stopped = client.stop_chat_tasks(remote_chat_id).await?;
        if !client.list_chat_task_ids(remote_chat_id).await?.is_empty() {
            return Err(AppCoreError::OpenWebUiTaskStillActive);
        }
        Ok(stopped)
    }

    pub async fn openwebui_chat_task_ids(
        &self,
        instance_id: Uuid,
        conversation_id: ConversationId,
    ) -> Result<Vec<String>, AppCoreError> {
        let conversation = self
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        let instance_key = instance_id.to_string();
        if conversation.sync_policy != SyncPolicy::Synced
            || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
        {
            return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
        }
        let instance = self
            .repository
            .load_openwebui_instance(instance_id)?
            .ok_or(AppCoreError::OpenWebUiInstanceNotFound(instance_id))?;
        let remote_chat_id = conversation
            .remote_mappings
            .get(&instance_key)
            .ok_or(AppCoreError::OpenWebUiChatNotSynchronized)?;
        let client = self.openwebui_client_for_instance(&instance)?;
        Ok(client.list_chat_task_ids(remote_chat_id).await?)
    }

    pub async fn reconcile_openwebui_generation_tasks(
        &mut self,
        instance_id: Uuid,
        conversation_id: ConversationId,
    ) -> Result<Conversation, AppCoreError> {
        let instance_key = instance_id.to_string();
        let conversation = self
            .repository
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        if conversation.sync_policy != SyncPolicy::Synced
            || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
        {
            return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
        }
        if !conversation.messages.iter().any(|message| {
            message.role == MessageRole::Assistant
                && message.generation_route() == Some(GenerationRoute::OpenWebUi)
                && matches!(
                    message.generation_state(),
                    Some(GenerationState::Interrupted | GenerationState::Failed)
                )
        }) {
            return Ok(conversation);
        }
        let remote_chat_id = conversation
            .remote_mappings
            .get(&instance_key)
            .ok_or(AppCoreError::OpenWebUiChatNotSynchronized)?
            .clone();
        let instance = self
            .repository
            .load_openwebui_instance(instance_id)?
            .ok_or(AppCoreError::OpenWebUiInstanceNotFound(instance_id))?;
        let client = self.openwebui_client_for_instance(&instance)?;
        let task_status = if client.list_chat_task_ids(&remote_chat_id).await?.is_empty() {
            "inactive"
        } else {
            "active"
        };
        let mut latest = self
            .repository
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        if latest.sync_policy != SyncPolicy::Synced
            || latest.sync_instance_id.as_deref() != Some(instance_key.as_str())
            || latest
                .remote_mappings
                .get(&instance_key)
                .map(String::as_str)
                != Some(remote_chat_id.as_str())
        {
            return Ok(latest);
        }
        let mut changed = false;
        for message in &mut latest.messages {
            if message.role == MessageRole::Assistant
                && message.generation_route() == Some(GenerationRoute::OpenWebUi)
                && matches!(
                    message.generation_state(),
                    Some(GenerationState::Interrupted | GenerationState::Failed)
                )
                && message
                    .metadata
                    .get("generation.remote_task_status")
                    .map(String::as_str)
                    != Some(task_status)
            {
                message
                    .metadata
                    .insert("generation.remote_task_status".into(), task_status.into());
                changed = true;
            }
        }
        if changed {
            self.repository.save_conversation(&latest)?;
        }
        Ok(latest)
    }

    pub async fn start_openwebui_search(
        &mut self,
        instance_id: Uuid,
        conversation_id: ConversationId,
        selected_model: &str,
        assistant_id: Uuid,
        session_id: Uuid,
        messages: Vec<Value>,
    ) -> Result<OpenWebUiCompletionStream, AppCoreError> {
        self.start_openwebui_completion(OpenWebUiTurnRequest {
            instance_id,
            conversation_id,
            selected_model: selected_model.to_owned(),
            assistant_id,
            session_id,
            messages,
            web_search_enabled: true,
        })
        .await
    }

    pub async fn start_openwebui_chat(
        &mut self,
        instance_id: Uuid,
        conversation_id: ConversationId,
        selected_model: &str,
        assistant_id: Uuid,
        session_id: Uuid,
        messages: Vec<Value>,
    ) -> Result<OpenWebUiCompletionStream, AppCoreError> {
        self.start_openwebui_completion(OpenWebUiTurnRequest {
            instance_id,
            conversation_id,
            selected_model: selected_model.to_owned(),
            assistant_id,
            session_id,
            messages,
            web_search_enabled: false,
        })
        .await
    }

    async fn start_openwebui_completion(
        &mut self,
        turn: OpenWebUiTurnRequest,
    ) -> Result<OpenWebUiCompletionStream, AppCoreError> {
        let OpenWebUiTurnRequest {
            instance_id,
            conversation_id,
            selected_model,
            assistant_id,
            session_id,
            messages,
            web_search_enabled,
        } = turn;
        let instance_key = instance_id.to_string();
        let conversation = self
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        if conversation.sync_policy != SyncPolicy::Synced
            || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
        {
            return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
        }
        let assistant_remote_id = assistant_id.to_string();
        let local_assistant = conversation
            .messages
            .iter()
            .find(|message| {
                message.role == MessageRole::Assistant
                    && message.remote_mappings.get(&instance_key) == Some(&assistant_remote_id)
            })
            .ok_or(AppCoreError::OpenWebUiAssistantNotFound)?;
        let user_id = local_assistant.parent_id;
        let instance = self
            .repository
            .load_openwebui_instance(instance_id)?
            .ok_or(AppCoreError::OpenWebUiInstanceNotFound(instance_id))?;
        if web_search_enabled && instance.web_search != Some(true) {
            return Err(AppCoreError::WebSearchUnavailable);
        }

        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let state = self
                .openwebui_sync_status(instance_id, conversation_id)?
                .ok_or(AppCoreError::OpenWebUiSyncNotReady)?
                .state;
            match state {
                SyncQueueState::Completed => break,
                SyncQueueState::Conflict | SyncQueueState::Error => {
                    return Err(AppCoreError::OpenWebUiSyncNotReady);
                }
                SyncQueueState::Pending => {
                    if self
                        .process_next_openwebui_sync(instance_id, 60_000)
                        .await?
                        .is_none()
                    {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
                SyncQueueState::Processing => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
            if Instant::now() >= deadline {
                return Err(AppCoreError::OpenWebUiSyncNotReady);
            }
        }

        let conversation = self
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        let user_remote_id = conversation
            .messages
            .iter()
            .find(|message| Some(message.id) == user_id && message.role == MessageRole::User)
            .and_then(|message| message.remote_mappings.get(&instance_key))
            .ok_or(AppCoreError::OpenWebUiAssistantNotFound)?
            .clone();
        let chat_id = conversation
            .remote_mappings
            .get(&instance_key)
            .ok_or(AppCoreError::OpenWebUiChatNotSynchronized)?
            .clone();
        let assistant_id = assistant_id.to_string();
        let client = self.openwebui_client_for_instance(&instance)?;
        let remote = client.get_chat(&chat_id).await?;
        let remote_assistant = remote
            .get("chat")
            .and_then(|chat| chat.get("history"))
            .and_then(|history| history.get("messages"))
            .and_then(|messages| messages.get(&assistant_id));
        let remote_user = remote
            .pointer("/chat/history/messages")
            .and_then(|messages| messages.get(&user_remote_id));
        if remote
            .pointer("/chat/history/currentId")
            .and_then(Value::as_str)
            != Some(assistant_id.as_str())
            || remote_assistant
                .and_then(|message| message.get("role"))
                .and_then(Value::as_str)
                != Some("assistant")
            || remote_assistant
                .and_then(|message| message.get("done"))
                .and_then(Value::as_bool)
                != Some(false)
            || remote_assistant
                .and_then(|message| message.get("parentId"))
                .and_then(Value::as_str)
                != Some(user_remote_id.as_str())
            || remote_user
                .and_then(|message| message.get("role"))
                .and_then(Value::as_str)
                != Some("user")
        {
            return Err(AppCoreError::OpenWebUiAssistantNotFound);
        }
        let model = if instance
            .model_ids
            .iter()
            .any(|model| model == &selected_model)
        {
            selected_model.to_owned()
        } else {
            instance
                .model_ids
                .first()
                .cloned()
                .ok_or(AppCoreError::WebSearchUnavailable)?
        };
        let session_id = session_id.to_string();
        let request = if web_search_enabled {
            OpenWebUiCompletionRequest::web_search(
                &model,
                &chat_id,
                &assistant_id,
                &session_id,
                &messages,
                remote_user.unwrap(),
            )
        } else {
            OpenWebUiCompletionRequest::chat(
                &model,
                &chat_id,
                &assistant_id,
                &session_id,
                &messages,
                remote_user.unwrap(),
            )
        };
        Ok(client.stream_chat_completion(request).await?)
    }

    pub fn append_openwebui_assistant_placeholder(
        &mut self,
        conversation: &mut Conversation,
        parent_id: Option<MessageId>,
        instance_id: Uuid,
        remote_message_id: Uuid,
    ) -> Result<MessageId, AppCoreError> {
        let instance_key = instance_id.to_string();
        if conversation.sync_policy != SyncPolicy::Synced
            || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
        {
            return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
        }
        let message_id = conversation.append_message(
            parent_id,
            MessageRole::Assistant,
            vec![ContentBlock::Text(String::new())],
            Some("openwebui-search".to_owned()),
            None,
        )?;
        let message = conversation
            .messages
            .iter_mut()
            .find(|message| message.id == message_id)
            .ok_or(AppCoreError::OpenWebUiAssistantNotFound)?;
        message
            .remote_mappings
            .insert(instance_key, remote_message_id.to_string());
        message
            .metadata
            .insert("openwebui.incomplete".to_owned(), "true".to_owned());
        self.save_conversation_by_policy(conversation)?;
        Ok(message_id)
    }

    pub fn update_openwebui_assistant_content(
        &mut self,
        conversation: &mut Conversation,
        message_id: MessageId,
        instance_id: Uuid,
        content: String,
    ) -> Result<(), AppCoreError> {
        let instance_key = instance_id.to_string();
        if conversation.sync_policy != SyncPolicy::Synced
            || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
        {
            return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
        }
        let message = conversation
            .messages
            .iter_mut()
            .find(|message| message.id == message_id)
            .ok_or(AppCoreError::OpenWebUiAssistantNotFound)?;
        if !message.remote_mappings.contains_key(&instance_key) {
            return Err(AppCoreError::OpenWebUiAssistantNotFound);
        }
        let timestamp_ms = now_ms();
        let content_blocks = vec![ContentBlock::Text(content)];
        self.repository.update_message_content_with_timestamp(
            conversation.id,
            message_id,
            content_blocks.clone(),
            timestamp_ms,
            timestamp_ms,
        )?;
        message.content_blocks = content_blocks;
        message.timestamp_ms = timestamp_ms;
        conversation.updated_at_ms = timestamp_ms;
        Ok(())
    }

    pub fn complete_openwebui_assistant_placeholder(
        &mut self,
        conversation: &mut Conversation,
        message_id: MessageId,
        instance_id: Uuid,
    ) -> Result<(), AppCoreError> {
        let instance_key = instance_id.to_string();
        if conversation.sync_policy != SyncPolicy::Synced
            || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
        {
            return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
        }
        let message = conversation
            .messages
            .iter_mut()
            .find(|message| message.id == message_id)
            .ok_or(AppCoreError::OpenWebUiAssistantNotFound)?;
        if !message.remote_mappings.contains_key(&instance_key) {
            return Err(AppCoreError::OpenWebUiAssistantNotFound);
        }
        message.metadata.remove("openwebui.incomplete");
        self.repository.save_conversation(conversation)?;
        Ok(())
    }

    pub fn upload_conflict_as_new_remote(
        &mut self,
        instance_id: Uuid,
        conversation_id: ConversationId,
    ) -> Result<SyncQueueItem, AppCoreError> {
        self.repository
            .load_openwebui_instance(instance_id)?
            .ok_or(AppCoreError::OpenWebUiInstanceNotFound(instance_id))?;
        let mut conversation = self
            .repository
            .load_conversation(conversation_id)?
            .ok_or(AppCoreError::ConversationNotFound(conversation_id))?;
        let instance_key = instance_id.to_string();
        if conversation.sync_policy != SyncPolicy::Synced
            || conversation.sync_instance_id.as_deref() != Some(instance_key.as_str())
        {
            return Err(AppCoreError::SyncPolicyDoesNotAllowUpload);
        }
        let status = self
            .openwebui_sync_status(instance_id, conversation_id)?
            .ok_or(AppCoreError::SyncConflictNotFound)?;
        if status.state != SyncQueueState::Conflict {
            return Err(AppCoreError::SyncConflictNotFound);
        }
        conversation.remote_mappings.remove(&instance_key);
        for message in &mut conversation.messages {
            message.remote_mappings.remove(&instance_key);
        }
        self.repository
            .save_conversation_and_resolve_sync_conflict(&conversation, &instance_key, now_ms())
            .map_err(AppCoreError::from)
    }

    pub async fn process_next_openwebui_sync(
        &mut self,
        instance_id: Uuid,
        lease_duration_ms: i64,
    ) -> Result<Option<SyncQueueItem>, AppCoreError> {
        self.repository
            .load_openwebui_instance(instance_id)?
            .ok_or(AppCoreError::OpenWebUiInstanceNotFound(instance_id))?;
        let now = now_ms();
        let Some(item) =
            self.repository
                .claim_next_sync(&instance_id.to_string(), now, lease_duration_ms)?
        else {
            return Ok(None);
        };

        if item.object_type != SyncObjectType::Conversation
            || item.operation != SyncOperation::Upsert
        {
            self.repository
                .mark_sync_error(&item, "Unsupported sync object or operation")?;
            return self.load_processed_sync_item(item.id);
        }
        let local_id = Uuid::parse_str(&item.object_id)
            .map(ConversationId)
            .map_err(|_| AppCoreError::InvalidSyncConversationId(item.object_id.clone()));
        let outcome = match local_id {
            Ok(local_id) => {
                let conversation = self.repository.load_conversation(local_id)?;
                let selected_for_sync = conversation.as_ref().is_some_and(|conversation| {
                    conversation.sync_policy == SyncPolicy::Synced
                        && conversation.sync_instance_id.as_deref()
                            == Some(instance_id.to_string().as_str())
                });
                if !selected_for_sync {
                    self.repository.mark_sync_completed(&item)?;
                    return self.load_processed_sync_item(item.id);
                }
                let has_recovered_openwebui_generation =
                    conversation.as_ref().is_some_and(|conversation| {
                        conversation.messages.iter().any(|message| {
                            message.role == MessageRole::Assistant
                                && message.generation_route() == Some(GenerationRoute::OpenWebUi)
                                && matches!(
                                    message.generation_state(),
                                    Some(GenerationState::Interrupted | GenerationState::Failed)
                                )
                        })
                    });
                if has_recovered_openwebui_generation {
                    match self.openwebui_chat_task_ids(instance_id, local_id).await {
                        Ok(task_ids) if !task_ids.is_empty() => {
                            self.repository.schedule_sync_retry(
                                &item,
                                now.saturating_add(60_000),
                                "Open WebUI task remains active; postponing chat upload",
                            )?;
                            return self.load_processed_sync_item(item.id);
                        }
                        Err(error) => {
                            let (_, safe_error) = classify_sync_failure(&error);
                            self.repository.schedule_sync_retry(
                                &item,
                                now.saturating_add(60_000),
                                &safe_error,
                            )?;
                            return self.load_processed_sync_item(item.id);
                        }
                        Ok(_) => {}
                    }
                }
                let instance_key = instance_id.to_string();
                let has_remote_mapping = conversation.as_ref().is_some_and(|conversation| {
                    conversation.remote_mappings.contains_key(&instance_key)
                });
                if !has_remote_mapping && self.repository.remote_create_started(item.id)? {
                    self.repository.mark_sync_conflict(
                        &item,
                        "Remote chat creation outcome is unknown; check Open WebUI before resolving",
                    )?;
                    return self.load_processed_sync_item(item.id);
                }
                self.sync_openwebui_conversation_with_queue(instance_id, local_id, Some(&item))
                    .await
            }
            Err(error) => Err(error),
        };
        match outcome {
            Ok(_) => {
                self.repository.mark_sync_completed(&item)?;
            }
            Err(error) => {
                let (kind, safe_error) = classify_sync_failure(&error);
                match kind {
                    SyncFailureKind::Conflict => {
                        self.repository.mark_sync_conflict(&item, &safe_error)?;
                    }
                    SyncFailureKind::Retry if item.attempt_count < MAX_SYNC_ATTEMPTS => {
                        let delay = sync_retry_delay_ms(item.attempt_count);
                        self.repository.schedule_sync_retry(
                            &item,
                            now.saturating_add(delay),
                            &safe_error,
                        )?;
                    }
                    SyncFailureKind::Retry | SyncFailureKind::Permanent => {
                        self.repository.mark_sync_error(&item, &safe_error)?;
                    }
                }
            }
        }
        self.load_processed_sync_item(item.id)
    }

    fn load_processed_sync_item(
        &self,
        queue_id: Uuid,
    ) -> Result<Option<SyncQueueItem>, AppCoreError> {
        self.repository
            .load_sync_item(queue_id)?
            .ok_or(AppCoreError::SyncQueueItemNotFound(queue_id))
            .map(Some)
    }

    fn openwebui_client_for_instance(
        &self,
        instance: &OpenWebUiInstance,
    ) -> Result<OpenWebUiClient, AppCoreError> {
        let credential = self
            .secret_store
            .retrieve(instance.credential_id)?
            .ok_or(AppCoreError::MissingCredential(instance.credential_id))?;
        let auth = match instance.auth_mode {
            OpenWebUiAuthMode::ApiKey => OpenWebUiAuth::ApiKey(credential),
            OpenWebUiAuthMode::Password => OpenWebUiAuth::Password {
                email: instance.email.clone().unwrap_or_default(),
                password: credential,
            },
        };
        Ok(OpenWebUiClient::new(&instance.base_url, auth)?)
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

const MAX_SYNC_ATTEMPTS: i64 = 8;
const MAX_SYNC_RETRY_DELAY_MS: i64 = 300_000;

enum SyncFailureKind {
    Retry,
    Conflict,
    Permanent,
}

fn sync_retry_delay_ms(attempt_count: i64) -> i64 {
    let exponent = u32::try_from(attempt_count.saturating_sub(1).clamp(0, 9)).unwrap_or(0);
    1_000_i64
        .saturating_mul(1_i64 << exponent)
        .min(MAX_SYNC_RETRY_DELAY_MS)
}

fn classify_sync_failure(error: &AppCoreError) -> (SyncFailureKind, String) {
    match error {
        AppCoreError::RemoteMessageIdentityMismatch | AppCoreError::ConcurrentConversationEdit => (
            SyncFailureKind::Conflict,
            "Remote conversation conflict".into(),
        ),
        AppCoreError::RemoteChatDiverged => (
            SyncFailureKind::Conflict,
            "Remote chat changed or has no saved base; re-import or review before retrying".into(),
        ),
        AppCoreError::AmbiguousRemoteCreate => (
            SyncFailureKind::Conflict,
            "Remote chat creation outcome is unknown; check Open WebUI before resolving".into(),
        ),
        AppCoreError::OpenWebUi(
            OpenWebUiError::ChatReadbackMismatch
            | OpenWebUiError::InconsistentMessageOutput(_)
            | OpenWebUiError::UnsupportedMessageOutput(_)
            | OpenWebUiError::UnsafeOutputMerge
            | OpenWebUiError::RemoteMessageMissing(_)
            | OpenWebUiError::UnknownRemoteParent { .. }
            | OpenWebUiError::CyclicRemoteTree
            | OpenWebUiError::CurrentMessageNotLeaf(_),
        ) => (
            SyncFailureKind::Conflict,
            "Remote conversation changed".into(),
        ),
        AppCoreError::OpenWebUi(OpenWebUiError::HttpStatus {
            status: 409 | 412, ..
        }) => (
            SyncFailureKind::Conflict,
            "Remote conversation conflict".into(),
        ),
        AppCoreError::OpenWebUi(OpenWebUiError::HttpStatus { status, .. })
            if *status == 408 || *status == 429 || *status >= 500 =>
        {
            (SyncFailureKind::Retry, format!("Open WebUI HTTP {status}"))
        }
        AppCoreError::OpenWebUi(OpenWebUiError::Http(error))
            if error.is_timeout()
                || error.is_connect()
                || (error.is_request() && !error.is_builder()) =>
        {
            (
                SyncFailureKind::Retry,
                "Open WebUI connection unavailable".into(),
            )
        }
        _ => (SyncFailureKind::Permanent, "Synchronization failed".into()),
    }
}

#[cfg(test)]
mod sync_failure_tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn ambiguous_or_inconsistent_output_is_a_conflict_not_a_retry() {
        for error in [
            OpenWebUiError::UnsafeOutputMerge,
            OpenWebUiError::InconsistentMessageOutput("message-1".into()),
            OpenWebUiError::UnsupportedMessageOutput("message-2".into()),
        ] {
            let (kind, _) = classify_sync_failure(&AppCoreError::OpenWebUi(error));
            assert!(matches!(kind, SyncFailureKind::Conflict));
        }
    }

    #[test]
    fn connection_closed_after_request_is_retryable() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut request = [0; 2048];
            let read = stream.read(&mut request).unwrap();
            assert!(read > 0, "the local server must receive the request");
        });

        let error = reqwest::blocking::Client::new()
            .get(format!("http://{address}/api/v1/chats/probe"))
            .send()
            .expect_err("the server intentionally closes without an HTTP response");
        server.join().unwrap();
        let error_flags = (
            error.is_connect(),
            error.is_timeout(),
            error.is_request(),
            error.is_body(),
        );
        let (kind, safe_error) =
            classify_sync_failure(&AppCoreError::OpenWebUi(OpenWebUiError::Http(error)));

        assert!(
            matches!(kind, SyncFailureKind::Retry),
            "closed HTTP response should retry; flags={error_flags:?}, safe={safe_error}"
        );
    }

    #[test]
    fn request_builder_errors_are_not_retried() {
        let error = reqwest::blocking::Client::new()
            .get("not a URL")
            .send()
            .expect_err("invalid request URL should fail before network access");
        assert!(error.is_builder());

        let (kind, _) =
            classify_sync_failure(&AppCoreError::OpenWebUi(OpenWebUiError::Http(error)));
        assert!(matches!(kind, SyncFailureKind::Permanent));
    }
}
