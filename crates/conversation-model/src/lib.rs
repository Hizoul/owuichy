use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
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
pub struct TextAttachment {
    pub name: String,
    pub media_type: String,
    pub contents: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum ContentBlock {
    Text(String),
    Reasoning(String),
    Source(Source),
    Attachment(TextAttachment),
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncPolicy {
    Synced,
    #[default]
    LocalOnly,
    Temporary,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GenerationRoute {
    Direct,
    OpenWebUi,
}

impl GenerationRoute {
    fn from_metadata(value: &str) -> Option<Self> {
        match value {
            "direct" => Some(Self::Direct),
            "open_web_ui" => Some(Self::OpenWebUi),
            _ => None,
        }
    }

    fn as_metadata(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::OpenWebUi => "open_web_ui",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GenerationState {
    Running,
    Completed,
    Cancelled,
    Interrupted,
    Failed,
}

impl GenerationState {
    fn from_metadata(value: &str) -> Option<Self> {
        match value {
            "running" => Some(Self::Running),
            "completed" => Some(Self::Completed),
            "cancelled" => Some(Self::Cancelled),
            "interrupted" => Some(Self::Interrupted),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }

    fn as_metadata(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
            Self::Failed => "failed",
        }
    }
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

impl Message {
    pub fn generation_state(&self) -> Option<GenerationState> {
        self.metadata
            .get("generation.state")
            .and_then(|value| GenerationState::from_metadata(value))
    }

    pub fn generation_route(&self) -> Option<GenerationRoute> {
        self.metadata
            .get("generation.route")
            .and_then(|value| GenerationRoute::from_metadata(value))
    }

    pub fn generation_owner(&self) -> Option<&str> {
        self.metadata.get("generation.owner").map(String::as_str)
    }

    pub fn set_generation_operation(
        &mut self,
        route: GenerationRoute,
        state: GenerationState,
        owner: Option<&str>,
    ) {
        self.metadata
            .insert("generation.route".into(), route.as_metadata().into());
        self.metadata
            .insert("generation.state".into(), state.as_metadata().into());
        if let Some(owner) = owner {
            self.metadata
                .insert("generation.owner".into(), owner.to_owned());
        } else {
            self.metadata.remove("generation.owner");
        }
    }

    pub fn set_generation_state(&mut self, state: GenerationState) {
        self.metadata
            .insert("generation.state".into(), state.as_metadata().into());
        if state != GenerationState::Running {
            self.metadata.remove("generation.owner");
        }
    }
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BranchNavigationState {
    pub current: usize,
    pub total: usize,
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

    pub fn branch_navigation_state(&self) -> Option<BranchNavigationState> {
        self.active_branch_siblings()
            .map(|(_, index, total)| BranchNavigationState {
                current: index + 1,
                total,
            })
    }

    pub fn step_active_branch(&mut self, direction: i32) -> Option<BranchNavigationState> {
        if !matches!(direction, -1 | 1) {
            return None;
        }
        let (siblings, current_index, total) = self.active_branch_siblings()?;
        let next_index = current_index as i32 + direction;
        if next_index < 0 || next_index >= total as i32 {
            return None;
        }
        let mut leaf = siblings[next_index as usize];
        let mut visited = HashSet::new();
        while visited.insert(leaf) {
            let Some(child) = self
                .messages
                .iter()
                .filter(|message| message.parent_id == Some(leaf))
                .max_by_key(|message| message.timestamp_ms)
            else {
                break;
            };
            leaf = child.id;
        }
        self.active_message_id = Some(leaf);
        self.updated_at_ms = now_ms().max(self.updated_at_ms);
        Some(BranchNavigationState {
            current: next_index as usize + 1,
            total,
        })
    }

    pub fn step_branch_at_message(
        &mut self,
        message_id: MessageId,
        direction: i32,
    ) -> Option<BranchNavigationState> {
        if !matches!(direction, -1 | 1) {
            return None;
        }
        let mut current_id = message_id;
        let mut visited = HashSet::new();
        while visited.insert(current_id) {
            let message = self.messages.iter().find(|item| item.id == current_id)?;
            let siblings = self
                .messages
                .iter()
                .filter(|candidate| {
                    candidate.role == message.role && candidate.parent_id == message.parent_id
                })
                .map(|candidate| candidate.id)
                .collect::<Vec<_>>();
            if siblings.len() > 1 {
                let current_index = siblings.iter().position(|id| *id == current_id)?;
                let next_index = current_index as i32 + direction;
                if next_index < 0 || next_index >= siblings.len() as i32 {
                    return None;
                }
                let mut leaf = siblings[next_index as usize];
                let mut descendants = HashSet::new();
                while descendants.insert(leaf) {
                    let Some(child) = self
                        .messages
                        .iter()
                        .filter(|item| item.parent_id == Some(leaf))
                        .max_by_key(|item| item.timestamp_ms)
                    else {
                        break;
                    };
                    leaf = child.id;
                }
                self.active_message_id = Some(leaf);
                self.updated_at_ms = now_ms().max(self.updated_at_ms);
                return Some(BranchNavigationState {
                    current: next_index as usize + 1,
                    total: siblings.len(),
                });
            }
            let Some(parent_id) = message.parent_id else {
                break;
            };
            current_id = parent_id;
        }
        None
    }

    pub fn can_step_branch_at_message(&self, message_id: MessageId, direction: i32) -> bool {
        if !matches!(direction, -1 | 1) {
            return false;
        }
        let Some(state) = self.branch_navigation_state_at_message(message_id) else {
            return false;
        };
        let next = state.current as i32 - 1 + direction;
        next >= 0 && next < state.total as i32
    }

    pub fn branch_navigation_state_at_message(
        &self,
        message_id: MessageId,
    ) -> Option<BranchNavigationState> {
        let mut current_id = message_id;
        let mut visited = HashSet::new();
        while visited.insert(current_id) {
            let message = self.messages.iter().find(|item| item.id == current_id)?;
            let siblings = self
                .messages
                .iter()
                .filter(|candidate| {
                    candidate.role == message.role && candidate.parent_id == message.parent_id
                })
                .map(|candidate| candidate.id)
                .collect::<Vec<_>>();
            if siblings.len() > 1 {
                let current = siblings.iter().position(|id| *id == current_id)?;
                return Some(BranchNavigationState {
                    current: current + 1,
                    total: siblings.len(),
                });
            }
            let Some(parent_id) = message.parent_id else {
                break;
            };
            current_id = parent_id;
        }
        None
    }

    fn active_branch_siblings(&self) -> Option<(Vec<MessageId>, usize, usize)> {
        let mut current = self.active_message_id?;
        let mut visited = HashSet::new();
        while visited.insert(current) {
            let message = self.messages.iter().find(|message| message.id == current)?;
            if matches!(message.role, MessageRole::Assistant | MessageRole::User) {
                let siblings = self
                    .messages
                    .iter()
                    .filter(|candidate| {
                        candidate.role == message.role && candidate.parent_id == message.parent_id
                    })
                    .map(|candidate| candidate.id)
                    .collect::<Vec<_>>();
                if siblings.len() > 1 {
                    let index = siblings.iter().position(|id| *id == message.id)?;
                    let total = siblings.len();
                    return Some((siblings, index, total));
                }
            }
            let Some(parent_id) = message.parent_id else {
                break;
            };
            current = parent_id;
        }
        None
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
