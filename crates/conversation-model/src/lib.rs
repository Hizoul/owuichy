use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct ConversationId(pub Uuid);

impl std::fmt::Display for ConversationId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, formatter)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(transparent)]
pub struct MessageId(pub Uuid);

impl std::fmt::Display for MessageId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, formatter)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageRole {
    System,
    User,
    Assistant,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Source {
    pub title: String,
    pub url: String,
    pub snippet: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum ContentBlock {
    Text(String),
    Reasoning(String),
    Source(Source),
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncPolicy {
    Synced,
    #[default]
    LocalOnly,
    Temporary,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Message {
    pub id: MessageId,
    pub parent_id: Option<MessageId>,
    pub role: MessageRole,
    pub timestamp_ms: i64,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub content_blocks: Vec<ContentBlock>,
    pub metadata: BTreeMap<String, String>,
    #[serde(default)]
    pub remote_mappings: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Conversation {
    pub id: ConversationId,
    pub title: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub active_message_id: Option<MessageId>,
    pub messages: Vec<Message>,
    pub remote_mappings: BTreeMap<String, String>,
    #[serde(default)]
    pub sync_policy: SyncPolicy,
    #[serde(default)]
    pub sync_instance_id: Option<String>,
}

impl Conversation {
    pub fn new(title: impl Into<String>) -> Self {
        let now = now_ms();
        Self {
            id: ConversationId(Uuid::new_v4()),
            title: title.into(),
            created_at_ms: now,
            updated_at_ms: now,
            active_message_id: None,
            messages: Vec::new(),
            remote_mappings: BTreeMap::new(),
            sync_policy: SyncPolicy::LocalOnly,
            sync_instance_id: None,
        }
    }

    pub fn append_message(
        &mut self,
        parent_id: Option<MessageId>,
        role: MessageRole,
        content_blocks: Vec<ContentBlock>,
        provider: Option<String>,
        model: Option<String>,
    ) -> Result<MessageId, ModelError> {
        if let Some(parent_id) = parent_id {
            if !self.messages.iter().any(|message| message.id == parent_id) {
                return Err(ModelError::UnknownParent(parent_id));
            }
        }

        let now = now_ms().max(self.updated_at_ms);
        let id = MessageId(Uuid::new_v4());
        self.messages.push(Message {
            id,
            parent_id,
            role,
            timestamp_ms: now,
            provider,
            model,
            content_blocks,
            metadata: BTreeMap::new(),
            remote_mappings: BTreeMap::new(),
        });
        self.active_message_id = Some(id);
        self.updated_at_ms = now;
        Ok(id)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ModelError {
    #[error("parent message {0} does not exist in this conversation")]
    UnknownParent(MessageId),
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or_default()
}
