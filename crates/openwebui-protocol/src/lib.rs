use conversation_model::{ContentBlock, Conversation, MessageId, MessageRole, SyncPolicy};
use omarchy_owui_secret_storage::SecretValue;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use thiserror::Error;
use tokio::sync::Mutex;
use url::Url;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum OpenWebUiError {
    #[error("Open WebUI base URL must be HTTP(S) without credentials, query, or fragment")]
    InvalidBaseUrl,
    #[error(transparent)]
    Url(#[from] url::ParseError),
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("Open WebUI {endpoint} returned HTTP {status}")]
    HttpStatus { endpoint: &'static str, status: u16 },
    #[error("Open WebUI sign-in response did not contain a token")]
    MissingToken,
    #[error("Open WebUI completion response did not contain assistant content")]
    MissingAssistantContent,
    #[error("Open WebUI model response did not contain a model list")]
    MissingModels,
    #[error("Open WebUI model response contained an entry without an id")]
    MissingModelId,
    #[error("conversation has no active message")]
    MissingActiveMessage,
    #[error("active message {0} does not exist in the conversation")]
    ActiveMessageNotFound(MessageId),
    #[error("message {message_id} references missing parent {parent_id}")]
    MissingParent {
        message_id: MessageId,
        parent_id: MessageId,
    },
    #[error("multiple local messages map to remote id {0}")]
    DuplicateRemoteId(String),
    #[error("conversation contains reasoning blocks that this Open WebUI chat adapter cannot yet represent")]
    UnsupportedReasoning,
    #[error("Open WebUI chat has no history.messages object")]
    MissingChatHistory,
    #[error("Open WebUI chat has no current message id")]
    MissingCurrentMessage,
    #[error("Open WebUI response has no remote chat id")]
    MissingRemoteChatId,
    #[error("Open WebUI message {0} has an invalid timestamp")]
    InvalidTimestamp(String),
    #[error("Open WebUI message {0} has unsupported or missing content")]
    UnsupportedMessageContent(String),
    #[error("Open WebUI message {0} has unsupported role {1}")]
    UnsupportedMessageRole(String, String),
    #[error("Open WebUI message {message_id} references unknown parent {parent_id}")]
    UnknownRemoteParent {
        message_id: String,
        parent_id: String,
    },
    #[error("Open WebUI message {0} has a non-string parent id")]
    InvalidParentId(String),
    #[error("Open WebUI chat history contains a parent cycle")]
    CyclicRemoteTree,
    #[error("Open WebUI current message {0} is not a leaf")]
    CurrentMessageNotLeaf(String),
    #[error("previously mapped Open WebUI message {0} is missing from history")]
    RemoteMessageMissing(String),
}

pub enum OpenWebUiAuth {
    ApiKey(SecretValue),
    Password {
        email: String,
        password: SecretValue,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
pub struct OpenWebUiModel {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpenWebUiCapabilities {
    pub version: Option<String>,
    pub web_search: Option<bool>,
    pub websocket: Option<bool>,
    pub models: Vec<OpenWebUiModel>,
}

pub struct OpenWebUiClient {
    client: Client,
    base_url: Url,
    auth: OpenWebUiAuth,
    session_token: Mutex<Option<SecretValue>>,
}

#[derive(Serialize)]
struct SignInRequest<'a> {
    email: &'a str,
    password: &'a str,
}

#[derive(Serialize)]
struct WebSearchFeature {
    web_search: bool,
}

#[derive(Serialize)]
pub struct OpenWebUiCompletionRequest<'a> {
    pub model: &'a str,
    pub messages: &'a [Value],
    pub stream: bool,
    pub chat_id: &'a str,
    pub id: &'a str,
    pub session_id: &'a str,
    features: WebSearchFeature,
}

impl<'a> OpenWebUiCompletionRequest<'a> {
    pub fn web_search(
        model: &'a str,
        chat_id: &'a str,
        assistant_id: &'a str,
        session_id: &'a str,
        messages: &'a [Value],
    ) -> Self {
        Self {
            model,
            messages,
            stream: true,
            chat_id,
            id: assistant_id,
            session_id,
            features: WebSearchFeature { web_search: true },
        }
    }
}

#[derive(Deserialize)]
struct SignInResponse {
    token: Option<String>,
    access_token: Option<String>,
}

impl OpenWebUiClient {
    pub fn new(base_url: &str, auth: OpenWebUiAuth) -> Result<Self, OpenWebUiError> {
        let mut base_url = Url::parse(base_url)?;
        if !matches!(base_url.scheme(), "http" | "https")
            || base_url.host().is_none()
            || !base_url.username().is_empty()
            || base_url.password().is_some()
            || base_url.query().is_some()
            || base_url.fragment().is_some()
        {
            return Err(OpenWebUiError::InvalidBaseUrl);
        }
        if !base_url.path().ends_with('/') {
            let path = format!("{}/", base_url.path());
            base_url.set_path(&path);
        }
        Ok(Self {
            client: Client::builder().timeout(Duration::from_secs(30)).build()?,
            base_url,
            auth,
            session_token: Mutex::new(None),
        })
    }

    pub async fn authenticate(&self) -> Result<(), OpenWebUiError> {
        let _token = self.bearer_token().await?;
        Ok(())
    }

    pub async fn get_config(&self) -> Result<Value, OpenWebUiError> {
        self.get_json("api/config").await
    }

    pub async fn list_models(&self) -> Result<Vec<OpenWebUiModel>, OpenWebUiError> {
        let response = self.get_json("api/models").await?;
        let entries = if let Some(entries) = response.as_array() {
            entries
        } else if let Some(entries) = response.get("data").and_then(Value::as_array) {
            entries
        } else if let Some(entries) = response.get("models").and_then(Value::as_array) {
            entries
        } else {
            return Err(OpenWebUiError::MissingModels);
        };
        entries
            .iter()
            .map(|entry| {
                if let Some(id) = entry.as_str() {
                    return Ok(OpenWebUiModel {
                        id: id.to_owned(),
                        name: None,
                    });
                }
                let id = entry
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or(OpenWebUiError::MissingModelId)?;
                Ok(OpenWebUiModel {
                    id: id.to_owned(),
                    name: entry.get("name").and_then(Value::as_str).map(str::to_owned),
                })
            })
            .collect()
    }

    pub async fn get_chat(&self, chat_id: &str) -> Result<Value, OpenWebUiError> {
        let token = self.bearer_token().await?;
        let response = self
            .client
            .get(self.chat_url(chat_id)?)
            .bearer_auth(token.expose_secret())
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(OpenWebUiError::HttpStatus {
                endpoint: "api/v1/chats/{id}",
                status: response.status().as_u16(),
            });
        }
        Ok(response.json().await?)
    }

    pub async fn create_chat(&self, payload: &Value) -> Result<Value, OpenWebUiError> {
        let token = self.bearer_token().await?;
        let response = self
            .client
            .post(self.base_url.join("api/v1/chats/new")?)
            .bearer_auth(token.expose_secret())
            .json(payload)
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(OpenWebUiError::HttpStatus {
                endpoint: "api/v1/chats/new",
                status: response.status().as_u16(),
            });
        }
        Ok(response.json().await?)
    }

    pub async fn update_chat(&self, chat_id: &str, payload: &Value) -> Result<(), OpenWebUiError> {
        let token = self.bearer_token().await?;
        let response = self
            .client
            .post(self.chat_url(chat_id)?)
            .bearer_auth(token.expose_secret())
            .json(payload)
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(OpenWebUiError::HttpStatus {
                endpoint: "api/v1/chats/{id}",
                status: response.status().as_u16(),
            });
        }
        Ok(())
    }

    pub async fn delete_chat(&self, chat_id: &str) -> Result<(), OpenWebUiError> {
        let token = self.bearer_token().await?;
        let response = self
            .client
            .delete(self.chat_url(chat_id)?)
            .bearer_auth(token.expose_secret())
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(OpenWebUiError::HttpStatus {
                endpoint: "api/v1/chats/{id}",
                status: response.status().as_u16(),
            });
        }
        Ok(())
    }

    fn chat_url(&self, chat_id: &str) -> Result<Url, OpenWebUiError> {
        let mut url = self.base_url.join("api/v1/chats")?;
        url.path_segments_mut()
            .map_err(|_| OpenWebUiError::InvalidBaseUrl)?
            .push(chat_id);
        Ok(url)
    }

    pub async fn discover_capabilities(&self) -> Result<OpenWebUiCapabilities, OpenWebUiError> {
        let config = self.get_config().await?;
        let models = self.list_models().await?;
        Ok(OpenWebUiCapabilities {
            version: config
                .get("version")
                .and_then(Value::as_str)
                .map(str::to_owned),
            web_search: bool_at_paths(
                &config,
                &[
                    &["features", "web_search"],
                    &["features", "enable_web_search"],
                    &["web_search"],
                ],
            ),
            websocket: bool_at_paths(
                &config,
                &[
                    &["features", "websocket"],
                    &["features", "enable_websocket"],
                    &["websocket"],
                ],
            ),
            models,
        })
    }

    async fn get_json(&self, endpoint: &'static str) -> Result<Value, OpenWebUiError> {
        let token = self.bearer_token().await?;
        let response = self
            .client
            .get(self.base_url.join(endpoint)?)
            .bearer_auth(token.expose_secret())
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(OpenWebUiError::HttpStatus {
                endpoint,
                status: response.status().as_u16(),
            });
        }
        Ok(response.json().await?)
    }

    async fn bearer_token(&self) -> Result<SecretValue, OpenWebUiError> {
        let mut cached = self.session_token.lock().await;
        if let Some(token) = cached.as_ref() {
            return Ok(SecretValue::new(token.expose_secret().to_owned()));
        }
        match &self.auth {
            OpenWebUiAuth::ApiKey(api_key) => {
                Ok(SecretValue::new(api_key.expose_secret().to_owned()))
            }
            OpenWebUiAuth::Password { email, password } => {
                let response = self
                    .client
                    .post(self.base_url.join("api/v1/auths/signin")?)
                    .json(&SignInRequest {
                        email,
                        password: password.expose_secret(),
                    })
                    .send()
                    .await?;
                if !response.status().is_success() {
                    return Err(OpenWebUiError::HttpStatus {
                        endpoint: "api/v1/auths/signin",
                        status: response.status().as_u16(),
                    });
                }
                let body = response.json::<SignInResponse>().await?;
                let token = body
                    .token
                    .or(body.access_token)
                    .filter(|token| !token.trim().is_empty())
                    .ok_or(OpenWebUiError::MissingToken)?;
                let token = SecretValue::new(token);
                let result = SecretValue::new(token.expose_secret().to_owned());
                *cached = Some(token);
                Ok(result)
            }
        }
    }
}

fn bool_at_paths(value: &Value, paths: &[&[&str]]) -> Option<bool> {
    paths.iter().find_map(|path| {
        path.iter()
            .try_fold(value, |current, segment| current.get(*segment))
            .and_then(Value::as_bool)
    })
}

pub fn to_openwebui_chat(
    conversation: &Conversation,
    model: &str,
    local_to_remote: &HashMap<MessageId, String>,
) -> Result<Value, OpenWebUiError> {
    let messages_by_id = conversation
        .messages
        .iter()
        .map(|message| (message.id, message))
        .collect::<HashMap<_, _>>();
    let active_id = conversation
        .active_message_id
        .ok_or(OpenWebUiError::MissingActiveMessage)?;
    if !messages_by_id.contains_key(&active_id) {
        return Err(OpenWebUiError::ActiveMessageNotFound(active_id));
    }

    let mut wire_ids = HashMap::with_capacity(conversation.messages.len());
    let mut unique_remote_ids = HashSet::with_capacity(conversation.messages.len());
    for message in &conversation.messages {
        let remote_id = local_to_remote
            .get(&message.id)
            .cloned()
            .unwrap_or_else(|| message.id.to_string());
        if !unique_remote_ids.insert(remote_id.clone()) {
            return Err(OpenWebUiError::DuplicateRemoteId(remote_id));
        }
        if let Some(parent_id) = message.parent_id {
            if !messages_by_id.contains_key(&parent_id) {
                return Err(OpenWebUiError::MissingParent {
                    message_id: message.id,
                    parent_id,
                });
            }
        }
        wire_ids.insert(message.id, remote_id);
    }

    let mut history_messages = Map::new();
    let mut flat_messages = Vec::with_capacity(conversation.messages.len());
    for message in &conversation.messages {
        let remote_id = &wire_ids[&message.id];
        let parent_id = message.parent_id.map(|id| wire_ids[&id].clone());
        let children_ids = conversation
            .messages
            .iter()
            .filter(|candidate| candidate.parent_id == Some(message.id))
            .map(|candidate| wire_ids[&candidate.id].clone())
            .collect::<Vec<_>>();
        let mut text = String::new();
        for block in &message.content_blocks {
            match block {
                ContentBlock::Text(value) => text.push_str(value),
                ContentBlock::Reasoning(_) => return Err(OpenWebUiError::UnsupportedReasoning),
            }
        }
        let role = match message.role {
            MessageRole::System => "system",
            MessageRole::User => "user",
            MessageRole::Assistant => "assistant",
        };
        let mut wire = json!({
            "id": remote_id,
            "parentId": parent_id,
            "childrenIds": children_ids,
            "role": role,
            "content": text,
            "timestamp": message.timestamp_ms / 1_000,
        });
        if matches!(message.role, MessageRole::Assistant) {
            let assistant_model = message.model.as_deref().unwrap_or(model);
            wire["model"] = json!(assistant_model);
            wire["modelName"] = json!(assistant_model);
            wire["done"] = json!(true);
        }
        if let Some(extensions) = message.metadata.get("openwebui.wire_extensions") {
            let extensions: Value = serde_json::from_str(extensions)?;
            if let Some(extensions) = extensions.as_object() {
                for (key, value) in extensions {
                    if !wire
                        .as_object()
                        .is_some_and(|object| object.contains_key(key))
                    {
                        wire[key] = value.clone();
                    }
                }
            }
        }
        history_messages.insert(remote_id.clone(), wire.clone());
        flat_messages.push(wire);
    }
    let remote_active_id = &wire_ids[&active_id];

    Ok(json!({
        "chat": {
            "title": conversation.title,
            "models": [model],
            "messages": flat_messages,
            "history": {
                "currentId": remote_active_id,
                "messages": history_messages,
            },
        },
        "meta": {},
        "pinned": false,
        "folder_id": null,
    }))
}

pub fn parse_chat_completion(response: &Value) -> Result<String, OpenWebUiError> {
    response
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .and_then(|choice| choice.get("message"))
        .and_then(|message| message.get("content"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(OpenWebUiError::MissingAssistantContent)
}

pub fn from_openwebui_chat(
    response: &Value,
    instance_id: &str,
    existing: Option<Conversation>,
) -> Result<Conversation, OpenWebUiError> {
    let chat = response.get("chat").unwrap_or(response);
    let remote_chat_id = response
        .get("id")
        .or_else(|| chat.get("id"))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .ok_or(OpenWebUiError::MissingRemoteChatId)?;
    let history = chat
        .get("history")
        .ok_or(OpenWebUiError::MissingChatHistory)?;
    let remote_messages = history
        .get("messages")
        .and_then(Value::as_object)
        .ok_or(OpenWebUiError::MissingChatHistory)?;
    let current_remote_id = history
        .get("currentId")
        .or_else(|| history.get("current_id"))
        .and_then(Value::as_str);

    let is_new_conversation = existing.is_none();
    let mut conversation = existing.unwrap_or_else(|| {
        Conversation::new(
            chat.get("title")
                .and_then(Value::as_str)
                .unwrap_or("Imported conversation"),
        )
    });
    if let Some(title) = chat.get("title").and_then(Value::as_str) {
        conversation.title = title.to_owned();
    }
    conversation
        .remote_mappings
        .insert(instance_id.to_owned(), remote_chat_id.to_owned());
    conversation.sync_policy = SyncPolicy::Synced;
    conversation.sync_instance_id = Some(instance_id.to_owned());

    let mut remote_to_local = HashMap::with_capacity(remote_messages.len());
    let mut remote_parent_ids = HashMap::with_capacity(remote_messages.len());
    let mut entries = Vec::with_capacity(remote_messages.len());
    for (map_id, wire) in remote_messages {
        let remote_id = wire
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or(map_id)
            .to_owned();
        if remote_to_local.contains_key(&remote_id) {
            return Err(OpenWebUiError::DuplicateRemoteId(remote_id));
        }
        let existing_message = conversation.messages.iter().find(|message| {
            message
                .remote_mappings
                .get(instance_id)
                .is_some_and(|mapped_id| mapped_id == &remote_id)
        });
        let local_id = existing_message
            .map(|message| message.id)
            .or_else(|| {
                conversation
                    .messages
                    .iter()
                    .find(|message| message.id.to_string() == remote_id)
                    .map(|message| message.id)
            })
            .unwrap_or_else(|| conversation_model::MessageId(Uuid::new_v4()));
        remote_to_local.insert(remote_id.clone(), local_id);
        if map_id != remote_id.as_str()
            && remote_to_local
                .insert(map_id.to_owned(), local_id)
                .is_some()
        {
            return Err(OpenWebUiError::DuplicateRemoteId(map_id.to_owned()));
        }
        let parent = match wire.get("parentId").or_else(|| wire.get("parent_id")) {
            None | Some(Value::Null) => None,
            Some(Value::String(parent_id)) => Some(parent_id.clone()),
            Some(_) => return Err(OpenWebUiError::InvalidParentId(remote_id)),
        };
        remote_parent_ids.insert(remote_id.clone(), parent);
        entries.push((remote_id, wire));
    }
    for (message_id, parent_id) in &remote_parent_ids {
        if let Some(parent_id) = parent_id {
            if !remote_to_local.contains_key(parent_id) {
                return Err(OpenWebUiError::UnknownRemoteParent {
                    message_id: message_id.clone(),
                    parent_id: parent_id.clone(),
                });
            }
        }
    }
    let mut local_parents = HashMap::new();
    for (message_id, parent_id) in &remote_parent_ids {
        if let Some(parent_id) = parent_id {
            local_parents.insert(remote_to_local[message_id], remote_to_local[parent_id]);
        }
    }
    for start in local_parents.keys() {
        let mut seen = HashSet::new();
        let mut current = *start;
        while let Some(parent) = local_parents.get(&current) {
            if !seen.insert(current) {
                return Err(OpenWebUiError::CyclicRemoteTree);
            }
            current = *parent;
        }
    }
    for message in &conversation.messages {
        if let Some(remote_id) = message.remote_mappings.get(instance_id) {
            if !remote_to_local.contains_key(remote_id) {
                return Err(OpenWebUiError::RemoteMessageMissing(remote_id.clone()));
            }
        }
    }

    if let Some(current_remote_id) = current_remote_id {
        let current_local_id = *remote_to_local
            .get(current_remote_id)
            .ok_or(OpenWebUiError::MissingCurrentMessage)?;
        if local_parents
            .values()
            .any(|parent| *parent == current_local_id)
        {
            return Err(OpenWebUiError::CurrentMessageNotLeaf(
                current_remote_id.to_owned(),
            ));
        }
        conversation.active_message_id = Some(current_local_id);
    } else if !remote_messages.is_empty() {
        return Err(OpenWebUiError::MissingCurrentMessage);
    } else {
        conversation.active_message_id = None;
    }

    let mut imported_messages = Vec::with_capacity(entries.len());
    for (remote_id, wire) in entries {
        let local_id = remote_to_local[&remote_id];
        let parent_remote_id = remote_parent_ids[&remote_id].as_deref();
        let parent_id = parent_remote_id
            .map(|parent_id| {
                remote_to_local.get(parent_id).copied().ok_or_else(|| {
                    OpenWebUiError::UnknownRemoteParent {
                        message_id: remote_id.clone(),
                        parent_id: parent_id.to_owned(),
                    }
                })
            })
            .transpose()?;
        let role_value = wire.get("role").and_then(Value::as_str).ok_or_else(|| {
            OpenWebUiError::UnsupportedMessageRole(remote_id.clone(), "<missing>".into())
        })?;
        let role = match role_value {
            "system" => MessageRole::System,
            "user" => MessageRole::User,
            "assistant" => MessageRole::Assistant,
            other => {
                return Err(OpenWebUiError::UnsupportedMessageRole(
                    remote_id,
                    other.to_owned(),
                ))
            }
        };
        let content = wire
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| OpenWebUiError::UnsupportedMessageContent(remote_id.clone()))?;
        let timestamp_seconds = wire
            .get("timestamp")
            .and_then(|timestamp| {
                timestamp.as_i64().or_else(|| {
                    timestamp
                        .as_u64()
                        .and_then(|value| i64::try_from(value).ok())
                })
            })
            .ok_or_else(|| OpenWebUiError::InvalidTimestamp(remote_id.clone()))?;
        let timestamp_ms = timestamp_seconds
            .checked_mul(1_000)
            .ok_or_else(|| OpenWebUiError::InvalidTimestamp(remote_id.clone()))?;
        let mut metadata = conversation
            .messages
            .iter()
            .find(|message| message.id == local_id)
            .map(|message| message.metadata.clone())
            .unwrap_or_default();
        let mut wire_extensions = Map::new();
        if let Some(fields) = wire.as_object() {
            for key in ["sources", "output"] {
                if let Some(value) = fields.get(key) {
                    wire_extensions.insert(key.to_owned(), value.clone());
                }
            }
        }
        if !wire_extensions.is_empty() {
            metadata.insert(
                "openwebui.wire_extensions".to_owned(),
                Value::Object(wire_extensions).to_string(),
            );
        }
        let mut remote_mappings = conversation
            .messages
            .iter()
            .find(|message| message.id == local_id)
            .map(|message| message.remote_mappings.clone())
            .unwrap_or_default();
        remote_mappings.insert(instance_id.to_owned(), remote_id);
        imported_messages.push(conversation_model::Message {
            id: local_id,
            parent_id,
            role,
            timestamp_ms,
            provider: None,
            model: wire.get("model").and_then(Value::as_str).map(str::to_owned),
            content_blocks: vec![ContentBlock::Text(content.to_owned())],
            metadata,
            remote_mappings: remote_mappings.into_iter().collect(),
        });
    }
    imported_messages.sort_by_key(|message| (message.timestamp_ms, message.id.to_string()));
    conversation
        .messages
        .retain(|message| !message.remote_mappings.contains_key(instance_id));
    conversation.messages.extend(imported_messages);
    conversation
        .messages
        .sort_by_key(|message| (message.timestamp_ms, message.id.to_string()));
    if let (Some(first), Some(last)) = (
        conversation
            .messages
            .iter()
            .map(|message| message.timestamp_ms)
            .min(),
        conversation
            .messages
            .iter()
            .map(|message| message.timestamp_ms)
            .max(),
    ) {
        if is_new_conversation {
            conversation.created_at_ms = first;
        }
        conversation.updated_at_ms = conversation.updated_at_ms.max(last);
    }
    Ok(conversation)
}
