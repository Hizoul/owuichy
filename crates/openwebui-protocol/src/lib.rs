use conversation_model::{ContentBlock, Conversation, MessageId, MessageRole};
use omarchy_owui_secret_storage::SecretValue;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use thiserror::Error;
use tokio::sync::Mutex;
use url::Url;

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
            client: Client::new(),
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
            wire["model"] = json!(model);
            wire["modelName"] = json!(model);
            wire["done"] = json!(true);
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
