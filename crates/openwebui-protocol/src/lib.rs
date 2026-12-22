use conversation_model::{
    ContentBlock, Conversation, GenerationState, MessageId, MessageRole, Source, TextAttachment,
};
use futures_util::{Stream, StreamExt};
use owuichy_secret_storage::SecretValue;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::pin::Pin;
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
    #[error("Open WebUI completion returned unexpected content type {0}")]
    UnexpectedStreamContentType(String),
    #[error("Open WebUI completion returned JSON (fields {fields:?}, choices={contains_choices}, error={contains_error})")]
    UnexpectedCompletionJson {
        fields: Vec<String>,
        contains_choices: bool,
        contains_error: bool,
    },
    #[error("Open WebUI sign-in response did not contain a token")]
    MissingToken,
    #[error("Open WebUI completion response did not contain assistant content")]
    MissingAssistantContent,
    #[error("Open WebUI paused this response and is waiting for you in the Open WebUI web app (pending tool: {tool})")]
    AwaitingUserInput { tool: String },
    #[error("Open WebUI Search task exceeded the response timeout")]
    SearchTaskTimeout,
    #[error("Open WebUI Search task response did not contain task_ids")]
    MissingSearchTaskIds,
    #[error("Open WebUI chat list exceeded the pagination safety bound")]
    ChatListPaginationLimit,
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
    #[error("Open WebUI message {0} has structured output that disagrees with its content")]
    InconsistentMessageOutput(String),
    #[error("Open WebUI message {0} uses unsupported structured output content")]
    UnsupportedMessageOutput(String),
    #[error("Open WebUI output metadata cannot be merged without changing its association")]
    UnsafeOutputMerge,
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
    #[error("Open WebUI readback changed uploaded content, tree or preserved metadata")]
    ChatReadbackMismatch,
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
    stream_client: Client,
    base_url: Url,
    auth: OpenWebUiAuth,
    session_token: Mutex<Option<SecretValue>>,
    task_timing: OpenWebUiTaskTiming,
}

/// Polling policy for the chat-record/run task stream. Open WebUI acknowledges a
/// chat-backed completion before it has written anything, so the client cannot
/// treat "no run and no content yet" as terminal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OpenWebUiTaskTiming {
    /// Delay between two run-listing/chat-record polls.
    pub poll_interval: Duration,
    /// Grace period for the server to register a run or write content after the
    /// acknowledgement, and for a run that stopped reporting progress to settle.
    pub settle_window: Duration,
    /// Upper bound for one chat-backed generation.
    pub total_timeout: Duration,
}

impl Default for OpenWebUiTaskTiming {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_millis(250),
            settle_window: TASK_SETTLE_WINDOW,
            total_timeout: Duration::from_secs(600),
        }
    }
}

/// What the persisted chat record says about one assistant message.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OpenWebUiGenerationObservation {
    /// The message's `done` flag; `false` when the message is absent.
    pub done: bool,
    pub content: String,
    /// Name of the tool call Open WebUI is waiting on in the browser
    /// (`ask_user`, or a tool approval). Open WebUI pauses the run for these,
    /// so the run listing is empty while it waits.
    pub awaiting_tool: Option<String>,
}

/// Combined view of a mapped generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OpenWebUiGenerationStatus {
    /// The run listing contains a run for this chat.
    Running,
    /// The assistant message is finished.
    Completed,
    /// Open WebUI paused the run until the user answers in its web UI.
    AwaitingInput { tool: String },
    /// No run and no finished message. The server may still register the run.
    Unconfirmed,
}

/// Classifies a mapped generation from the run listing (`None` when the server
/// does not serve it) and the persisted chat record.
pub fn classify_openwebui_generation(
    runs: Option<&[String]>,
    observation: &OpenWebUiGenerationObservation,
) -> OpenWebUiGenerationStatus {
    if runs.is_some_and(|run_ids| !run_ids.is_empty()) {
        return OpenWebUiGenerationStatus::Running;
    }
    if observation.done {
        return OpenWebUiGenerationStatus::Completed;
    }
    match &observation.awaiting_tool {
        Some(tool) => OpenWebUiGenerationStatus::AwaitingInput { tool: tool.clone() },
        None => OpenWebUiGenerationStatus::Unconfirmed,
    }
}

/// Reads one assistant message out of an Open WebUI chat record.
///
/// A `function_call` output item that is still `pending`/`requires_approval`
/// without a matching `function_call_output` is a pause Open WebUI only lifts
/// from its own web UI: the REST chat update ignores changes to `output`, so a
/// native client cannot answer it.
pub fn observe_openwebui_generation(
    chat: &Value,
    assistant_id: &str,
) -> OpenWebUiGenerationObservation {
    let Some(message) = chat
        .pointer("/chat/history/messages")
        .and_then(|messages| messages.get(assistant_id))
    else {
        return OpenWebUiGenerationObservation::default();
    };
    let done = message
        .get("done")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let content = message
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let awaiting_tool = message
        .get("output")
        .and_then(Value::as_array)
        .and_then(|items| {
            let answered = items
                .iter()
                .filter(|item| {
                    item.get("type").and_then(Value::as_str) == Some("function_call_output")
                })
                .filter_map(|item| item.get("call_id").and_then(Value::as_str))
                .collect::<HashSet<_>>();
            items.iter().find_map(|item| {
                if item.get("type").and_then(Value::as_str) != Some("function_call") {
                    return None;
                }
                let status = item.get("status").and_then(Value::as_str)?;
                if !matches!(status, "pending" | "requires_approval") {
                    return None;
                }
                let call_id = item
                    .get("call_id")
                    .or_else(|| item.get("id"))
                    .and_then(Value::as_str);
                if call_id.is_some_and(|id| answered.contains(id)) {
                    return None;
                }
                item.get("name").and_then(Value::as_str).map(str::to_owned)
            })
        });
    OpenWebUiGenerationObservation {
        done,
        content,
        awaiting_tool,
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OpenWebUiCompletionDelta {
    pub content: Option<String>,
    pub reasoning: Option<String>,
    pub replace: bool,
}

pub type OpenWebUiCompletionStream =
    Pin<Box<dyn Stream<Item = Result<OpenWebUiCompletionDelta, OpenWebUiError>> + Send>>;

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
struct BackgroundTasks {
    title_generation: bool,
    tags_generation: bool,
    follow_up_generation: bool,
}

#[derive(Serialize)]
pub struct OpenWebUiCompletionRequest<'a> {
    pub model: &'a str,
    pub messages: &'a [Value],
    pub user_message: &'a Value,
    pub stream: bool,
    pub chat_id: &'a str,
    pub id: &'a str,
    pub session_id: &'a str,
    features: WebSearchFeature,
    background_tasks: BackgroundTasks,
}

impl<'a> OpenWebUiCompletionRequest<'a> {
    pub fn chat(
        model: &'a str,
        chat_id: &'a str,
        assistant_id: &'a str,
        session_id: &'a str,
        messages: &'a [Value],
        user_message: &'a Value,
    ) -> Self {
        Self {
            model,
            messages,
            user_message,
            stream: true,
            chat_id,
            id: assistant_id,
            session_id,
            features: WebSearchFeature { web_search: false },
            background_tasks: BackgroundTasks {
                title_generation: true,
                tags_generation: false,
                follow_up_generation: false,
            },
        }
    }

    pub fn web_search(
        model: &'a str,
        chat_id: &'a str,
        assistant_id: &'a str,
        session_id: &'a str,
        messages: &'a [Value],
        user_message: &'a Value,
    ) -> Self {
        Self {
            model,
            messages,
            user_message,
            stream: true,
            chat_id,
            id: assistant_id,
            session_id,
            features: WebSearchFeature { web_search: true },
            background_tasks: BackgroundTasks {
                title_generation: true,
                tags_generation: false,
                follow_up_generation: false,
            },
        }
    }
}

#[derive(Deserialize)]
struct SignInResponse {
    token: Option<String>,
    access_token: Option<String>,
}

pub fn openwebui_chat_title(response: &Value) -> Option<&str> {
    response
        .get("title")
        .and_then(Value::as_str)
        .filter(|title| !title.trim().is_empty())
        .or_else(|| {
            response
                .get("chat")
                .and_then(|chat| chat.get("title"))
                .and_then(Value::as_str)
                .filter(|title| !title.trim().is_empty())
        })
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
            stream_client: Client::builder()
                .timeout(Duration::from_secs(300))
                .build()?,
            base_url,
            auth,
            session_token: Mutex::new(None),
            task_timing: OpenWebUiTaskTiming::default(),
        })
    }

    /// Overrides the run-listing/chat-record polling policy. Short windows keep
    /// the protocol tests fast; production uses the default.
    pub fn with_task_timing(mut self, timing: OpenWebUiTaskTiming) -> Self {
        self.task_timing = timing;
        self
    }

    pub async fn authenticate(&self) -> Result<(), OpenWebUiError> {
        let _token = self.bearer_token().await?;
        Ok(())
    }

    pub async fn get_config(&self) -> Result<Value, OpenWebUiError> {
        self.get_json("api/config").await
    }

    /// The server's default model id: the admin `default_models` setting from
    /// `/api/config` (comma separated; first entry wins), falling back to the
    /// user's own first pinned model in their UI settings.
    pub async fn default_model(&self) -> Result<Option<String>, OpenWebUiError> {
        let config = self.get_config().await?;
        let from_config = config.get("default_models").and_then(|value| match value {
            Value::String(text) => text
                .split(',')
                .map(str::trim)
                .find(|id| !id.is_empty())
                .map(str::to_owned),
            Value::Array(items) => items
                .iter()
                .filter_map(Value::as_str)
                .find(|id| !id.trim().is_empty())
                .map(str::to_owned),
            _ => None,
        });
        if from_config.is_some() {
            return Ok(from_config);
        }
        let settings = self.get_json("api/v1/users/user/settings").await?;
        Ok(settings
            .pointer("/ui/models")
            .and_then(Value::as_array)
            .and_then(|models| models.iter().find_map(Value::as_str))
            .map(str::to_owned))
    }

    /// Server-side chat search (`/api/v1/chats/search`): matches titles and
    /// message content. Returns the matching chats' JSON (`id`, `title`, ...).
    pub async fn search_chats(&self, text: &str) -> Result<Vec<Value>, OpenWebUiError> {
        let token = self.bearer_token().await?;
        let endpoint = self.base_url.join("api/v1/chats/search")?;
        let response = self
            .client
            .get(endpoint)
            .bearer_auth(token.expose_secret())
            .query(&[("text", text), ("page", "1")])
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(OpenWebUiError::HttpStatus {
                endpoint: "api/v1/chats/search",
                status: response.status().as_u16(),
            });
        }
        Ok(response.json().await?)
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

    pub async fn stream_web_search_completion(
        &self,
        request: OpenWebUiCompletionRequest<'_>,
    ) -> Result<OpenWebUiCompletionStream, OpenWebUiError> {
        self.stream_chat_completion(request).await
    }

    pub async fn stream_chat_completion(
        &self,
        request: OpenWebUiCompletionRequest<'_>,
    ) -> Result<OpenWebUiCompletionStream, OpenWebUiError> {
        let token = self.bearer_token().await?;
        let response = self
            .stream_client
            .post(self.base_url.join("api/chat/completions")?)
            .bearer_auth(token.expose_secret())
            .json(&request)
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(OpenWebUiError::HttpStatus {
                endpoint: "api/chat/completions",
                status: response.status().as_u16(),
            });
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        if content_type
            .to_ascii_lowercase()
            .starts_with("application/json")
        {
            let body: Value = response.json().await?;
            let fields = body
                .as_object()
                .map(|object| object.keys().cloned().collect())
                .unwrap_or_default();
            let ack_chat_id = body.get("chat_id").and_then(Value::as_str);
            // Open WebUI 0.14 acknowledges with `run_ids`; 0.11 used `task_ids`.
            let task_ids = body
                .get("task_ids")
                .or_else(|| body.get("run_ids"))
                .and_then(Value::as_array);
            if ack_chat_id != Some(request.chat_id)
                || task_ids.is_none()
                || body.get("error").is_some()
                || body.get("detail").is_some()
            {
                return Err(OpenWebUiError::UnexpectedCompletionJson {
                    fields,
                    contains_choices: body.get("choices").is_some(),
                    contains_error: body.get("error").is_some() || body.get("detail").is_some(),
                });
            }
            return Ok(task_completion_stream(
                self.stream_client.clone(),
                self.base_url.clone(),
                token.expose_secret().to_owned(),
                request.chat_id.to_owned(),
                request.id.to_owned(),
                self.task_timing,
            ));
        }
        if !content_type
            .to_ascii_lowercase()
            .starts_with("text/event-stream")
        {
            return Err(OpenWebUiError::UnexpectedStreamContentType(content_type));
        }
        let mut bytes_stream = response.bytes_stream();
        let stream = async_stream::try_stream! {
            let mut pending = Vec::new();
            'chunks: while let Some(chunk) = bytes_stream.next().await {
                pending.extend_from_slice(&chunk?);
                while let Some((event_end, delimiter_len)) = sse_event_end(&pending) {
                    let event = pending.drain(..event_end + delimiter_len).collect::<Vec<_>>();
                    let event = &event[..event_end];
                    if sse_event_is_done(event) {
                        break 'chunks;
                    }
                    if let Some(delta) = parse_completion_delta(event)? {
                        yield delta;
                    }
                }
            }
            if !pending.is_empty() && !sse_event_is_done(&pending) {
                if let Some(delta) = parse_completion_delta(&pending)? {
                    yield delta;
                }
            }
        };
        Ok(Box::pin(stream))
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

    /// Returns `None` when the chat no longer exists. Open WebUI 0.14 answers a
    /// deleted chat with 401 ("not found") rather than 404, so 401 counts too.
    pub async fn get_chat_if_exists(&self, chat_id: &str) -> Result<Option<Value>, OpenWebUiError> {
        match self.get_chat(chat_id).await {
            Ok(chat) => Ok(Some(chat)),
            Err(OpenWebUiError::HttpStatus {
                status: 401 | 404 | 410,
                ..
            }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn list_chats(&self) -> Result<Vec<Value>, OpenWebUiError> {
        const PAGE_SIZE: usize = 60;
        const MAX_PAGES: usize = 1000;

        let token = self.bearer_token().await?;
        let endpoint = self.base_url.join("api/v1/chats/")?;
        let mut chats = Vec::new();
        for page in 1..=MAX_PAGES {
            let response = self
                .client
                .get(endpoint.clone())
                .bearer_auth(token.expose_secret())
                .query(&[
                    ("page", page.to_string()),
                    ("include_folders", "true".to_owned()),
                    ("include_pinned", "true".to_owned()),
                ])
                .send()
                .await?;
            if !response.status().is_success() {
                return Err(OpenWebUiError::HttpStatus {
                    endpoint: "api/v1/chats/",
                    status: response.status().as_u16(),
                });
            }
            let page_chats: Vec<Value> = response.json().await?;
            if page_chats
                .iter()
                .any(|chat| chat.get("id").and_then(Value::as_str).is_none())
            {
                return Err(OpenWebUiError::MissingRemoteChatId);
            }
            let is_last_page = page_chats.len() < PAGE_SIZE;
            chats.extend(page_chats);
            if is_last_page {
                return Ok(chats);
            }
        }
        Err(OpenWebUiError::ChatListPaginationLimit)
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

    pub async fn stop_chat_tasks(&self, chat_id: &str) -> Result<bool, OpenWebUiError> {
        let token = self.bearer_token().await?;
        let response = self
            .client
            .post(self.chat_runs_url(chat_id, true)?)
            .bearer_auth(token.expose_secret())
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(OpenWebUiError::HttpStatus {
                endpoint: "api/v1/chats/{id}/runs/cancel",
                status: response.status().as_u16(),
            });
        }
        // Servers that do not expose the task API answer with the web app's HTML;
        // there is no remote stop to confirm in that case.
        let Ok(body) = serde_json::from_str::<Value>(&response.text().await?) else {
            return Ok(false);
        };
        Ok(body.get("status").and_then(Value::as_bool).unwrap_or(false))
    }

    pub async fn list_chat_task_ids(&self, chat_id: &str) -> Result<Vec<String>, OpenWebUiError> {
        Ok(self
            .chat_task_ids_if_served(chat_id)
            .await?
            .unwrap_or_default())
    }

    /// Returns `None` when the server does not serve the task API (for example
    /// Open WebUI 0.14, where the route falls through to the web app's HTML).
    /// Callers must then decide completion from the chat record instead.
    pub async fn chat_task_ids_if_served(
        &self,
        chat_id: &str,
    ) -> Result<Option<Vec<String>>, OpenWebUiError> {
        let token = self.bearer_token().await?;
        let response = self
            .client
            .get(self.chat_runs_url(chat_id, false)?)
            .bearer_auth(token.expose_secret())
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(OpenWebUiError::HttpStatus {
                endpoint: "api/v1/chats/{id}/runs",
                status: response.status().as_u16(),
            });
        }
        let Ok(body) = serde_json::from_str::<Value>(&response.text().await?) else {
            return Ok(None);
        };
        let Some(task_ids) = body
            .get("run_ids")
            .or_else(|| body.get("task_ids"))
            .and_then(Value::as_array)
        else {
            return Ok(None);
        };
        Ok(Some(
            task_ids
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
        ))
    }

    /// Open WebUI 0.14 exposes a chat's background runs at
    /// `/api/v1/chats/{id}/runs` and cancels them at `.../runs/cancel`.
    fn chat_runs_url(&self, chat_id: &str, cancel: bool) -> Result<Url, OpenWebUiError> {
        let mut url = self.base_url.join("api/v1/chats")?;
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| OpenWebUiError::InvalidBaseUrl)?;
            segments.push(chat_id);
            segments.push("runs");
            if cancel {
                segments.push("cancel");
            }
        }
        Ok(url)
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
        let configured_web_search = bool_at_paths(
            &config,
            &[
                &["features", "web_search"],
                &["features", "enable_web_search"],
                &["web_search"],
            ],
        );
        let user_web_search = if configured_web_search == Some(true) {
            None
        } else {
            self.get_json("api/v1/auths/")
                .await
                .ok()
                .as_ref()
                .and_then(|user| user.pointer("/permissions/features/web_search"))
                .and_then(Value::as_bool)
        };
        let web_search = resolve_web_search_capability(configured_web_search, user_web_search);
        Ok(OpenWebUiCapabilities {
            version: config
                .get("version")
                .and_then(Value::as_str)
                .map(str::to_owned),
            web_search,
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
                // Clients are short-lived (one per sync batch, search, ...); share
                // sign-in sessions so we do not trip the server's signin rate limit.
                let cache_key = shared_session_key(self.base_url.as_str(), email, password);
                if let Some(token) = shared_session_token(&cache_key) {
                    *cached = Some(SecretValue::new(token.clone()));
                    return Ok(SecretValue::new(token));
                }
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
                store_shared_session_token(cache_key, token.expose_secret().to_owned());
                *cached = Some(token);
                Ok(result)
            }
        }
    }
}

const SHARED_SESSION_TTL: Duration = Duration::from_secs(15 * 60);
const TASK_SETTLE_WINDOW: Duration = Duration::from_secs(15);

type SharedSessions = std::sync::Mutex<HashMap<String, (std::time::Instant, String)>>;

fn shared_sessions() -> &'static SharedSessions {
    static SESSIONS: std::sync::OnceLock<SharedSessions> = std::sync::OnceLock::new();
    SESSIONS.get_or_init(Default::default)
}

fn shared_session_key(base_url: &str, email: &str, password: &SecretValue) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    password.expose_secret().hash(&mut hasher);
    format!("{base_url}\n{email}\n{:x}", hasher.finish())
}

fn shared_session_token(key: &str) -> Option<String> {
    let sessions = shared_sessions().lock().ok()?;
    sessions
        .get(key)
        .filter(|(stored_at, _)| stored_at.elapsed() < SHARED_SESSION_TTL)
        .map(|(_, token)| token.clone())
}

fn store_shared_session_token(key: String, token: String) {
    if let Ok(mut sessions) = shared_sessions().lock() {
        sessions.insert(key, (std::time::Instant::now(), token));
    }
}

fn bool_at_paths(value: &Value, paths: &[&[&str]]) -> Option<bool> {
    paths.iter().find_map(|path| {
        path.iter()
            .try_fold(value, |current, segment| current.get(*segment))
            .and_then(Value::as_bool)
    })
}

fn resolve_web_search_capability(
    configured: Option<bool>,
    user_permission: Option<bool>,
) -> Option<bool> {
    user_permission.or_else(|| configured.filter(|enabled| *enabled))
}

fn push_openwebui_output_segment(
    segments: &mut Vec<(bool, String)>,
    is_reasoning: bool,
    text: &str,
) {
    if let Some((last_is_reasoning, last_text)) = segments.last_mut() {
        if *last_is_reasoning == is_reasoning {
            last_text.push_str(text);
            return;
        }
    }
    segments.push((is_reasoning, text.to_owned()));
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
        let mut reasoning = String::new();
        let mut output_segments = Vec::new();
        let mut sources = Vec::new();
        for block in &message.content_blocks {
            match block {
                ContentBlock::Text(value) => {
                    text.push_str(value);
                    push_openwebui_output_segment(&mut output_segments, false, value);
                }
                ContentBlock::Reasoning(value) => {
                    reasoning.push_str(value);
                    push_openwebui_output_segment(&mut output_segments, true, value);
                }
                ContentBlock::Source(source) => sources.push(json!({
                    "title": source.title,
                    "url": source.url,
                    "snippet": source.snippet,
                })),
                ContentBlock::Attachment(attachment) => {
                    let mut attachment_text = String::new();
                    if !text.is_empty() {
                        text.push_str("\n\n");
                        attachment_text.push_str("\n\n");
                    }
                    text.push_str("[Attachment: ");
                    attachment_text.push_str("[Attachment: ");
                    text.push_str(&attachment.name);
                    attachment_text.push_str(&attachment.name);
                    text.push_str("]\n");
                    attachment_text.push_str("]\n");
                    text.push_str(&attachment.contents);
                    attachment_text.push_str(&attachment.contents);
                    push_openwebui_output_segment(&mut output_segments, false, &attachment_text);
                }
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
        if !sources.is_empty() {
            wire["sources"] = json!(sources);
        }
        if matches!(message.role, MessageRole::Assistant) {
            let assistant_model = message.model.as_deref().unwrap_or(model);
            wire["model"] = json!(assistant_model);
            wire["modelName"] = json!(assistant_model);
            wire["modelIdx"] = json!(0);
            let incomplete = message
                .metadata
                .get("openwebui.incomplete")
                .is_some_and(|value| value == "true")
                || matches!(
                    message.generation_state(),
                    Some(
                        GenerationState::Running
                            | GenerationState::Interrupted
                            | GenerationState::Failed
                    )
                );
            wire["done"] = json!(!incomplete);
            let has_imported_structured_output = message
                .metadata
                .get("openwebui.wire_extensions")
                .and_then(|extensions| serde_json::from_str::<Value>(extensions).ok())
                .and_then(|extensions| extensions.get("output").cloned())
                .and_then(|output| output.as_array().cloned())
                .is_some_and(|output| {
                    output.iter().any(|item| {
                        matches!(
                            item.get("type").and_then(Value::as_str),
                            Some("reasoning" | "message")
                        )
                    })
                });
            let has_reasoning = !reasoning.is_empty();
            if has_reasoning || has_imported_structured_output {
                let output_status = if incomplete {
                    "in_progress"
                } else {
                    "completed"
                };
                let mut output_segments = output_segments;
                if has_reasoning
                    && !output_segments
                        .iter()
                        .any(|(is_reasoning, _)| !is_reasoning)
                {
                    output_segments.push((false, String::new()));
                }
                let output = output_segments
                    .iter()
                    .enumerate()
                    .map(|(index, (is_reasoning, segment))| {
                        let (kind, id) = if *is_reasoning {
                            ("reasoning", format!("reasoning_{remote_id}_{index}"))
                        } else {
                            ("message", format!("message_{remote_id}_{index}"))
                        };
                        let mut item = json!({
                            "type": kind,
                            "id": id,
                            "status": output_status,
                            "content": [{"type": "output_text", "text": segment}]
                        });
                        if *is_reasoning {
                            item["start_tag"] = json!("<think>");
                            item["end_tag"] = json!("</think>");
                            item["attributes"] = json!({"type": "reasoning_content"});
                            item["summary"] = Value::Null;
                        }
                        item
                    })
                    .collect::<Vec<_>>();
                text = output_segments
                    .iter()
                    .filter(|(is_reasoning, _)| !is_reasoning)
                    .map(|(_, segment)| segment.as_str())
                    .filter(|segment| !segment.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                wire["content"] = json!(text);
                wire["output"] = json!(output);
            }
        }
        if let Some(extensions) = message.metadata.get("openwebui.wire_extensions") {
            let extensions: Value = serde_json::from_str(extensions)?;
            if let Some(extensions) = extensions.as_object() {
                for (key, value) in extensions {
                    if key == "output" {
                        continue;
                    }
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

fn output_item_merge_is_safe(original: &Value, update: &Value) -> bool {
    let original_parts = original
        .get("content")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let updated_parts = update
        .get("content")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let original_text_parts = original_parts
        .iter()
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("output_text"))
        .collect::<Vec<_>>();
    let updated_text_parts = updated_parts
        .iter()
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("output_text"))
        .collect::<Vec<_>>();
    let updated_text_count = updated_text_parts.len();
    let has_opaque_text_parts = original_text_parts.iter().any(|part| {
        part.as_object().is_some_and(|fields| {
            fields
                .keys()
                .any(|key| !matches!(key.as_str(), "type" | "text"))
        })
    });
    if has_opaque_text_parts && original_text_parts.len() > 1 {
        if original_text_parts.len() != updated_text_parts.len() {
            return false;
        }
        let mut signatures = HashSet::new();
        for (original, updated) in original_text_parts.iter().zip(&updated_text_parts) {
            let Some(text) = original.get("text").and_then(Value::as_str) else {
                return false;
            };
            if updated.get("text").and_then(Value::as_str) != Some(text)
                || !signatures.insert(text.to_owned())
            {
                return false;
            }
        }
    }
    let has_non_text_parts = original_parts
        .iter()
        .any(|part| part.get("type").and_then(Value::as_str) != Some("output_text"));
    if original_text_parts.len() != updated_text_count
        && (has_non_text_parts
            || original_text_parts.iter().any(|part| {
                part.as_object().is_some_and(|fields| {
                    fields
                        .keys()
                        .any(|key| !matches!(key.as_str(), "type" | "text"))
                })
            }))
    {
        return false;
    }
    for part in original_parts
        .iter()
        .filter(|part| part.get("type").and_then(Value::as_str) != Some("output_text"))
    {
        if part.get("text").is_some() && !updated_parts.contains(part) {
            return false;
        }
    }
    true
}

fn canonical_openwebui_output_items(items: &[Value]) -> Vec<&Value> {
    items
        .iter()
        .filter(|item| {
            item.get("type")
                .and_then(Value::as_str)
                .is_some_and(|kind| matches!(kind, "reasoning" | "message"))
        })
        .collect()
}

fn output_item_has_opaque_metadata(item: &Value) -> bool {
    item.as_object().is_some_and(|fields| {
        fields.keys().any(|key| {
            !matches!(
                key.as_str(),
                "type"
                    | "id"
                    | "status"
                    | "content"
                    | "role"
                    | "start_tag"
                    | "end_tag"
                    | "attributes"
                    | "summary"
            )
        })
    }) || item
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .any(|part| {
            part.as_object().is_some_and(|fields| {
                fields
                    .keys()
                    .any(|key| !matches!(key.as_str(), "type" | "text"))
            })
        })
}

fn output_item_text_signature(item: &Value) -> Option<String> {
    let parts = item.get("content")?.as_array()?;
    let mut signature = String::new();
    for part in parts {
        match part.get("text") {
            None | Some(Value::Null) => {}
            Some(Value::String(text)) => signature.push_str(text),
            Some(_) => return None,
        }
    }
    Some(signature)
}

fn corresponding_original_output_index(
    originals: &[&Value],
    updates: &[&Value],
    update_index: usize,
) -> Option<usize> {
    let update = *updates.get(update_index)?;
    if let Some(id) = update.get("id").and_then(Value::as_str) {
        let matches = originals
            .iter()
            .enumerate()
            .filter(|(_, original)| original.get("id").and_then(Value::as_str) == Some(id))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        if matches.len() == 1 {
            return matches.first().copied();
        }
    }
    if let Some(signature) = output_item_text_signature(update) {
        let original_matches = originals
            .iter()
            .enumerate()
            .filter(|(_, original)| output_item_text_signature(original) == Some(signature.clone()))
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let update_matches = updates
            .iter()
            .filter(|item| output_item_text_signature(item) == Some(signature.clone()))
            .count();
        if original_matches.len() == 1 && update_matches == 1 {
            return original_matches.first().copied();
        }
        if (original_matches.len() > 1 || update_matches > 1)
            && original_matches
                .iter()
                .any(|index| output_item_has_opaque_metadata(originals[*index]))
        {
            return None;
        }
    }
    if originals.len() == 1 && updates.len() == 1 {
        return Some(0);
    }
    (originals.len() == updates.len()
        && originals
            .iter()
            .all(|original| !output_item_has_opaque_metadata(original)))
    .then_some(update_index)
}

fn output_merge_is_safe(original: &[Value], update: &[Value]) -> bool {
    for kind in ["reasoning", "message"] {
        let originals = canonical_openwebui_output_items(original)
            .into_iter()
            .filter(|item| item.get("type").and_then(Value::as_str) == Some(kind))
            .collect::<Vec<_>>();
        let updates = canonical_openwebui_output_items(update)
            .into_iter()
            .filter(|item| item.get("type").and_then(Value::as_str) == Some(kind))
            .collect::<Vec<_>>();
        let mut matched = HashSet::new();
        for update_index in 0..updates.len() {
            if let Some(original_index) =
                corresponding_original_output_index(&originals, &updates, update_index)
            {
                if !matched.insert(original_index)
                    || !output_item_merge_is_safe(originals[original_index], updates[update_index])
                {
                    return false;
                }
            }
        }
        if originals.iter().enumerate().any(|(index, original)| {
            output_item_has_opaque_metadata(original) && !matched.contains(&index)
        }) {
            return false;
        }
    }
    true
}

fn merge_openwebui_output_item(original: &Value, update: &Value) -> Value {
    let Some(original_fields) = original.as_object() else {
        return update.clone();
    };
    let Some(update_fields) = update.as_object() else {
        return update.clone();
    };
    let mut merged = original_fields.clone();
    for (key, value) in update_fields {
        if key == "id" {
            continue;
        }
        if key == "content" {
            let update_text = value
                .as_array()
                .into_iter()
                .flatten()
                .filter(|part| part.get("type").and_then(Value::as_str) == Some("output_text"))
                .collect::<Vec<_>>();
            if update_text.is_empty() {
                merged.insert(key.clone(), value.clone());
                continue;
            }
            let mut content = Vec::new();
            let mut text_index = 0;
            for part in original
                .get("content")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if part.get("type").and_then(Value::as_str) == Some("output_text") {
                    if let Some(replacement) = update_text.get(text_index) {
                        content.push(merge_openwebui_output_item(part, replacement));
                        text_index += 1;
                    }
                } else {
                    content.push(part.clone());
                }
            }
            while let Some(replacement) = update_text.get(text_index) {
                content.push((*replacement).clone());
                text_index += 1;
            }
            merged.insert(key.clone(), json!(content));
        } else {
            merged.insert(key.clone(), value.clone());
        }
    }
    Value::Object(merged)
}

/// Overlay native-owned fields on the verified, instance-scoped remote snapshot.
/// Outer metadata is server-owned and is deliberately absent from update requests.
pub fn preserve_openwebui_chat_metadata(
    payload: &mut Value,
    base: &Value,
) -> Result<(), OpenWebUiError> {
    let base_chat = base.get("chat").ok_or(OpenWebUiError::MissingChatHistory)?;
    let base_history = base_chat
        .get("history")
        .and_then(Value::as_object)
        .ok_or(OpenWebUiError::MissingChatHistory)?;
    let base_messages = base_history
        .get("messages")
        .and_then(Value::as_object)
        .ok_or(OpenWebUiError::MissingChatHistory)?;
    let generated_messages = payload["chat"]["history"]["messages"]
        .as_object_mut()
        .ok_or(OpenWebUiError::MissingChatHistory)?;
    for (id, generated) in generated_messages.iter_mut() {
        let Some(original) = base_messages.get(id).and_then(Value::as_object) else {
            continue;
        };
        let mut merged = original.clone();
        let same_model = generated.get("model") == original.get("model");
        let same_sources = extract_search_sources(generated)
            == extract_search_sources(&Value::Object(original.clone()));
        // These server-owned fields are represented canonically in local content or
        // unscoped importer extensions. Never let that representation overwrite the
        // opaque value from this exact instance's verified snapshot.
        let mut wire_update = generated.as_object().unwrap().clone();
        wire_update.remove("output");
        if same_sources {
            wire_update.remove("sources");
        }
        if same_model {
            for key in ["modelName", "modelIdx"] {
                wire_update.remove(key);
            }
        }
        for (key, value) in wire_update {
            merged.insert(key.clone(), value.clone());
        }
        if let Some(generated_output) = generated.get("output").and_then(Value::as_array) {
            let original_output = original
                .get("output")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if !output_merge_is_safe(&original_output, generated_output) {
                return Err(OpenWebUiError::UnsafeOutputMerge);
            }
            let mut originals_by_kind = HashMap::<&str, Vec<&Value>>::new();
            for item in &original_output {
                if let Some(kind @ ("reasoning" | "message")) =
                    item.get("type").and_then(Value::as_str)
                {
                    originals_by_kind.entry(kind).or_default().push(item);
                }
            }
            let mut updates_by_kind = HashMap::<&str, Vec<&Value>>::new();
            for item in generated_output {
                if let Some(kind @ ("reasoning" | "message")) =
                    item.get("type").and_then(Value::as_str)
                {
                    updates_by_kind.entry(kind).or_default().push(item);
                }
            }
            let mut kind_indexes = HashMap::<&str, usize>::new();
            let updated_output = generated_output
                .iter()
                .filter(|item| {
                    item.get("type")
                        .and_then(Value::as_str)
                        .is_some_and(|kind| matches!(kind, "reasoning" | "message"))
                })
                .map(|update| {
                    let kind = update["type"].as_str().unwrap();
                    let index = kind_indexes.entry(kind).or_default();
                    let original = originals_by_kind.get(kind).and_then(|originals| {
                        updates_by_kind.get(kind).and_then(|updates| {
                            let original_index =
                                corresponding_original_output_index(originals, updates, *index)?;
                            let current = updates.get(*index)?;
                            (current == &update)
                                .then_some(original_index)
                                .and_then(|original_index| originals.get(original_index))
                        })
                    });
                    *index += 1;
                    original.map_or_else(
                        || update.clone(),
                        |original| merge_openwebui_output_item(original, update),
                    )
                })
                .collect::<Vec<_>>();
            let mut output = Vec::new();
            let mut inserted = false;
            for item in original_output {
                if matches!(
                    item.get("type").and_then(Value::as_str),
                    Some("reasoning" | "message")
                ) {
                    if !inserted {
                        output.extend(updated_output.iter().cloned());
                        inserted = true;
                    }
                } else {
                    output.push(item.clone());
                }
            }
            if !inserted {
                output.extend(updated_output);
            }
            merged.insert("output".to_owned(), json!(output));
        }
        *generated = Value::Object(merged);
    }
    // Keep the legacy projection consistent with the authoritative full history.
    let flat = payload["chat"]["messages"]
        .as_array()
        .ok_or(OpenWebUiError::MissingChatHistory)?
        .iter()
        .map(|message| {
            payload["chat"]["history"]["messages"][message["id"].as_str().unwrap_or_default()]
                .clone()
        })
        .collect::<Vec<_>>();
    payload["chat"]["messages"] = json!(flat);
    for (key, value) in base_history {
        if !matches!(key.as_str(), "messages" | "currentId" | "current_id") {
            payload["chat"]["history"][key] = value.clone();
        }
    }
    let base_chat = base_chat
        .as_object()
        .ok_or(OpenWebUiError::MissingChatHistory)?;
    for (key, value) in base_chat {
        if !matches!(key.as_str(), "title" | "messages" | "history" | "models") {
            payload["chat"][key] = value.clone();
        }
    }
    if let Some(models) = base_chat.get("models").and_then(Value::as_array) {
        let mut models = models.clone();
        for model in payload["chat"]["models"].as_array().into_iter().flatten() {
            if model.as_str().is_some_and(|model| !model.is_empty()) && !models.contains(model) {
                models.push(model.clone());
            }
        }
        payload["chat"]["models"] = json!(models);
    }
    // Never send defaults that could clear folders, pins, tags or future server fields.
    payload
        .as_object_mut()
        .ok_or(OpenWebUiError::MissingChatHistory)?
        .retain(|key, _| key == "chat");
    Ok(())
}

/// Validate write semantics before importing remote state or advancing the base.
/// Server-added fields and child ordering are allowed; loss or rewrites are not.
pub fn validate_openwebui_chat_readback(
    payload: &Value,
    remote_chat_id: &str,
    readback: &Value,
    base: Option<&Value>,
) -> Result<(), OpenWebUiError> {
    let mismatch = || OpenWebUiError::ChatReadbackMismatch;
    if readback.get("id").and_then(Value::as_str) != Some(remote_chat_id) {
        return Err(mismatch());
    }
    let expected = payload
        .get("chat")
        .and_then(Value::as_object)
        .ok_or_else(mismatch)?;
    let actual = readback
        .get("chat")
        .and_then(Value::as_object)
        .ok_or_else(mismatch)?;
    let expected_title = expected
        .get("title")
        .and_then(Value::as_str)
        .ok_or_else(mismatch)?;
    let actual_title = actual
        .get("title")
        .and_then(Value::as_str)
        .ok_or_else(mismatch)?;
    let root_title = readback.get("title").and_then(Value::as_str);
    if expected_title == "New conversation" {
        if actual_title != expected_title && root_title != Some(actual_title) {
            return Err(mismatch());
        }
    } else if actual_title != expected_title
        || root_title.is_some_and(|title| title != expected_title)
    {
        return Err(mismatch());
    }
    for (key, value) in expected {
        // history is authoritative; the legacy messages projection is not a second tree.
        if !matches!(key.as_str(), "title" | "history" | "messages")
            && actual.get(key) != Some(value)
        {
            return Err(mismatch());
        }
    }
    let expected_history = expected
        .get("history")
        .and_then(Value::as_object)
        .ok_or_else(mismatch)?;
    let actual_history = actual
        .get("history")
        .and_then(Value::as_object)
        .ok_or_else(mismatch)?;
    if let Some(current) = readback
        .get("current_message_id")
        .filter(|value| !value.is_null())
    {
        if Some(current) != expected_history.get("currentId") {
            return Err(mismatch());
        }
    }
    for (key, value) in expected_history {
        if key != "messages" && actual_history.get(key) != Some(value) {
            return Err(mismatch());
        }
    }
    let expected_messages = expected_history
        .get("messages")
        .and_then(Value::as_object)
        .ok_or_else(mismatch)?;
    let actual_messages = actual_history
        .get("messages")
        .and_then(Value::as_object)
        .ok_or_else(mismatch)?;
    if expected_messages
        .values()
        .any(|message| !openwebui_output_matches_content(message))
    {
        return Err(mismatch());
    }
    if expected_messages.len() != actual_messages.len() {
        return Err(mismatch());
    }
    for (id, message) in expected_messages {
        let actual_message = actual_messages
            .get(id)
            .and_then(Value::as_object)
            .ok_or_else(mismatch)?;
        for (key, value) in message.as_object().ok_or_else(mismatch)? {
            let actual_value = actual_message.get(key).ok_or_else(mismatch)?;
            if key == "childrenIds" {
                let expected_children = value.as_array().ok_or_else(mismatch)?;
                let actual_children = actual_value.as_array().ok_or_else(mismatch)?;
                let expected_ids = expected_children
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<HashSet<_>>();
                let actual_ids = actual_children
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<HashSet<_>>();
                if expected_ids != actual_ids
                    || expected_ids.len() != expected_children.len()
                    || actual_ids.len() != actual_children.len()
                {
                    return Err(mismatch());
                }
            } else if value != actual_value {
                return Err(mismatch());
            }
        }
    }
    if let Some(base) = base.and_then(Value::as_object) {
        for (key, value) in base {
            // These are lifecycle/observation fields, not opaque metadata.
            if !matches!(
                key.as_str(),
                "chat"
                    | "title"
                    | "updated_at"
                    | "last_read_at"
                    | "current_message_id"
                    | "context_usage"
            ) && readback.get(key) != Some(value)
            {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

fn task_completion_stream(
    client: Client,
    base_url: Url,
    token: String,
    chat_id: String,
    assistant_id: String,
    timing: OpenWebUiTaskTiming,
) -> OpenWebUiCompletionStream {
    let stream = async_stream::try_stream! {
        let deadline = tokio::time::Instant::now() + timing.total_timeout;
        // A task can be acknowledged before Open WebUI registers it or writes
        // the assistant content, so a briefly empty first poll is not a failure.
        let settle_deadline = tokio::time::Instant::now() + timing.settle_window;
        let mut previous_content = String::new();
        let mut last_progress = tokio::time::Instant::now();
        loop {
            if tokio::time::Instant::now() >= deadline {
                Err(OpenWebUiError::SearchTaskTimeout)?;
            }
            let mut tasks_url = base_url.join("api/v1/chats")?;
            tasks_url
                .path_segments_mut()
                .map_err(|_| OpenWebUiError::InvalidBaseUrl)?
                .push(&chat_id)
                .push("runs");
            let tasks_response = client
                .get(tasks_url)
                .bearer_auth(&token)
                .send()
                .await?;
            if !tasks_response.status().is_success() {
                Err(OpenWebUiError::HttpStatus {
                    endpoint: "api/v1/chats/{id}/runs",
                    status: tasks_response.status().as_u16(),
                })?;
            }
            // None when the task API is not served; completion then comes from the
            // assistant message's `done` flag below.
            let runs = match tasks_response.text().await {
                Ok(text) => serde_json::from_str::<Value>(&text).ok().and_then(|tasks| {
                    tasks
                        .get("run_ids")
                        .or_else(|| tasks.get("task_ids"))
                        .or_else(|| tasks.get("data").and_then(|data| data.get("task_ids")))
                        .and_then(Value::as_array)
                        .map(|run_ids| {
                            run_ids
                                .iter()
                                .filter_map(Value::as_str)
                                .map(str::to_owned)
                                .collect::<Vec<_>>()
                        })
                }),
                Err(_) => None,
            };

            let mut chat_url = base_url.join("api/v1/chats")?;
            chat_url
                .path_segments_mut()
                .map_err(|_| OpenWebUiError::InvalidBaseUrl)?
                .push(&chat_id);
            let chat_response = client
                .get(chat_url)
                .bearer_auth(&token)
                .send()
                .await?;
            if !chat_response.status().is_success() {
                Err(OpenWebUiError::HttpStatus {
                    endpoint: "api/v1/chats/{id}",
                    status: chat_response.status().as_u16(),
                })?;
            }
            let chat: Value = chat_response.json().await?;
            let observation = observe_openwebui_generation(&chat, &assistant_id);
            let current_content = observation.content.as_str();
            if current_content != previous_content {
                let replace = !current_content.starts_with(&previous_content);
                let content = if replace {
                    current_content.to_owned()
                } else {
                    current_content[previous_content.len()..].to_owned()
                };
                previous_content = current_content.to_owned();
                last_progress = tokio::time::Instant::now();
                if !content.is_empty() {
                    yield OpenWebUiCompletionDelta {
                        content: Some(content),
                        reasoning: None,
                        replace,
                    };
                }
            }
            // An empty run listing does not mean the generation ended: Open WebUI
            // pauses the run while it waits for a browser answer or approval, and
            // it acknowledges completions before the run is registered.
            match classify_openwebui_generation(runs.as_deref(), &observation) {
                OpenWebUiGenerationStatus::Running => {}
                OpenWebUiGenerationStatus::Completed if !previous_content.is_empty() => break,
                OpenWebUiGenerationStatus::Completed => {
                    if tokio::time::Instant::now() >= settle_deadline {
                        Err(OpenWebUiError::MissingAssistantContent)?;
                    }
                }
                OpenWebUiGenerationStatus::AwaitingInput { tool } => {
                    Err(OpenWebUiError::AwaitingUserInput { tool })?;
                }
                OpenWebUiGenerationStatus::Unconfirmed if previous_content.is_empty() => {
                    if tokio::time::Instant::now() >= settle_deadline {
                        Err(OpenWebUiError::MissingAssistantContent)?;
                    }
                }
                // Content that stopped growing without a completion signal: keep the
                // partial output locally and let reconciliation finish the turn.
                OpenWebUiGenerationStatus::Unconfirmed
                    if last_progress.elapsed() >= timing.settle_window => break,
                OpenWebUiGenerationStatus::Unconfirmed => {}
            }
            tokio::time::sleep(timing.poll_interval).await;
        }
    };
    Box::pin(stream)
}

fn sse_event_end(buffer: &[u8]) -> Option<(usize, usize)> {
    let lf = buffer
        .windows(2)
        .position(|window| window == b"\n\n")
        .map(|start| (start, 2));
    let crlf = buffer
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|start| (start, 4));
    match (lf, crlf) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (Some(found), None) | (None, Some(found)) => Some(found),
        (None, None) => None,
    }
}

fn sse_event_is_done(event: &[u8]) -> bool {
    event.split(|byte| *byte == b'\n').any(|line| {
        line.strip_suffix(b"\r")
            .unwrap_or(line)
            .strip_prefix(b"data:")
            .is_some_and(|data| data.trim_ascii() == b"[DONE]")
    })
}

fn parse_completion_delta(
    event: &[u8],
) -> Result<Option<OpenWebUiCompletionDelta>, OpenWebUiError> {
    let data = event
        .split(|byte| *byte == b'\n')
        .filter_map(|line| {
            line.strip_suffix(b"\r")
                .unwrap_or(line)
                .strip_prefix(b"data:")
                .map(|data| data.strip_prefix(b" ").unwrap_or(data))
        })
        .flatten()
        .copied()
        .collect::<Vec<_>>();
    if data.is_empty() {
        return Ok(None);
    }
    let value: Value = serde_json::from_slice(&data)?;
    let Some(delta) = value.pointer("/choices/0/delta") else {
        return Ok(None);
    };
    let content = delta
        .get("content")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let reasoning = delta
        .get("reasoning")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if content.is_none() && reasoning.is_none() {
        Ok(None)
    } else {
        Ok(Some(OpenWebUiCompletionDelta {
            content,
            reasoning,
            replace: false,
        }))
    }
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

fn normalize_source_entries(value: Option<&Value>) -> Vec<Source> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let nested = entry.get("source").unwrap_or(entry);
            let url = nested
                .get("url")
                .or_else(|| nested.get("link"))
                .or_else(|| entry.get("url"))
                .or_else(|| entry.get("link"))
                .and_then(Value::as_str)?;
            if url.is_empty() {
                return None;
            }
            let title = entry
                .get("title")
                .or_else(|| nested.get("title"))
                .or_else(|| entry.get("name"))
                .and_then(Value::as_str)
                .filter(|title| !title.is_empty())
                .unwrap_or(url);
            let snippet = entry
                .get("snippet")
                .or_else(|| entry.get("description"))
                .or_else(|| nested.get("snippet"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            Some(Source {
                title: title.to_owned(),
                url: url.to_owned(),
                snippet,
            })
        })
        .collect()
}

fn extract_search_sources(message: &Value) -> Vec<Source> {
    let mut sources = normalize_source_entries(message.get("sources"));
    let Some(output) = message.get("output").and_then(Value::as_array) else {
        return sources;
    };
    let search_call_ids = output
        .iter()
        .filter(|entry| {
            entry.get("type").and_then(Value::as_str) == Some("function_call")
                && entry.get("name").and_then(Value::as_str) == Some("search_web")
                && entry.get("status").and_then(Value::as_str) == Some("completed")
        })
        .filter_map(|entry| entry.get("call_id").and_then(Value::as_str))
        .collect::<HashSet<_>>();
    for entry in output.iter().filter(|entry| {
        entry.get("type").and_then(Value::as_str) == Some("function_call_output")
            && entry.get("status").and_then(Value::as_str) == Some("completed")
            && entry
                .get("call_id")
                .and_then(Value::as_str)
                .is_some_and(|call_id| search_call_ids.contains(call_id))
    }) {
        match entry.get("output") {
            Some(Value::Array(blocks)) => {
                for block in blocks {
                    if let Some(text) = block.get("text").and_then(Value::as_str) {
                        if let Ok(parsed) = serde_json::from_str::<Value>(text) {
                            sources.extend(normalize_source_entries(Some(
                                parsed.get("results").unwrap_or(&parsed),
                            )));
                        }
                    }
                }
            }
            Some(Value::String(text)) => {
                if let Ok(parsed) = serde_json::from_str::<Value>(text) {
                    sources.extend(normalize_source_entries(Some(
                        parsed.get("results").unwrap_or(&parsed),
                    )));
                }
            }
            _ => {}
        }
    }
    let mut seen_urls = HashSet::new();
    sources.retain(|source| seen_urls.insert(source.url.clone()));
    sources
}

fn extract_openwebui_output_blocks(message: &Value) -> Option<Vec<ContentBlock>> {
    let output = message.get("output")?.as_array()?;
    let mut blocks = Vec::new();
    let mut previous_visible_item_was_message = false;
    for item in output {
        let kind = item.get("type").and_then(Value::as_str);
        match kind {
            Some("reasoning" | "message") => {}
            _ => continue,
        }
        let Some(content) = item.get("content").and_then(Value::as_array) else {
            continue;
        };
        let text = content
            .iter()
            .filter(|part| {
                kind != Some("message")
                    || part.get("type").and_then(Value::as_str) == Some("output_text")
            })
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<String>();
        if !text.trim().is_empty() {
            if kind == Some("message") {
                let mut text = text;
                if previous_visible_item_was_message {
                    text.insert(0, '\n');
                }
                blocks.push(ContentBlock::Text(text));
                previous_visible_item_was_message = true;
            } else {
                blocks.push(ContentBlock::Reasoning(text));
                previous_visible_item_was_message = false;
            }
        }
    }
    (!blocks.is_empty()).then_some(blocks)
}

fn openwebui_output_matches_content(message: &Value) -> bool {
    let output = match message.get("output") {
        None | Some(Value::Null) => return true,
        Some(Value::Array(output)) => output,
        Some(_) => return false,
    };
    let message_items = output
        .iter()
        .filter(|item| item.get("type").and_then(Value::as_str) == Some("message"))
        .collect::<Vec<_>>();
    if message_items.is_empty() {
        return true;
    }
    let mut projected = Vec::with_capacity(message_items.len());
    for item in message_items {
        let Some(parts) = item.get("content").and_then(Value::as_array) else {
            return false;
        };
        let mut text = String::new();
        for part in parts {
            if part.get("type").and_then(Value::as_str) == Some("output_text") {
                let Some(part_text) = part.get("text").and_then(Value::as_str) else {
                    return false;
                };
                text.push_str(part_text);
            } else {
                match part.get("text") {
                    None | Some(Value::Null) => {}
                    Some(Value::String(part_text)) => text.push_str(part_text),
                    Some(_) => return false,
                }
            }
        }
        if !text.trim().is_empty() {
            projected.push(text);
        }
    }
    let projected = projected.join("\n");
    projected.is_empty()
        || message.get("content").and_then(Value::as_str) == Some(projected.as_str())
}

/// Import-side tolerance for how Open WebUI itself fills `content` next to
/// `output`. `output` is authoritative (blocks are built from it); `content`
/// is the legacy rendering, which legitimately differs when:
/// - it is empty while `output` holds the answer, or
/// - it carries `<details>` blocks (reasoning, tool calls) around the answer
///   text, and joins several answer segments differently.
///
/// Anything else still counts as an inconsistency.
fn openwebui_output_matches_content_on_import(message: &Value) -> bool {
    let Some(Value::Array(output)) = message.get("output") else {
        return false;
    };
    let mut projected = String::new();
    for item in output
        .iter()
        .filter(|item| item.get("type").and_then(Value::as_str) == Some("message"))
    {
        let Some(parts) = item.get("content").and_then(Value::as_array) else {
            return false;
        };
        for part in parts {
            match part.get("text") {
                None | Some(Value::Null) => {}
                Some(Value::String(text)) => projected.push_str(text),
                Some(_) => return false,
            }
        }
    }
    let content = message.get("content").and_then(Value::as_str).unwrap_or("");
    if content.trim().is_empty() {
        return true;
    }
    let without_whitespace = |text: &str| text.split_whitespace().collect::<String>();
    without_whitespace(&strip_details_blocks(content)) == without_whitespace(&projected)
}

/// Removes `<details ...>...</details>` blocks (an unterminated one drops the rest).
fn strip_details_blocks(content: &str) -> String {
    let mut stripped = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(start) = rest.find("<details") {
        stripped.push_str(&rest[..start]);
        match rest[start..].find("</details>") {
            Some(end) => rest = &rest[start + end + "</details>".len()..],
            None => return stripped,
        }
    }
    stripped.push_str(rest);
    stripped
}

fn openwebui_output_has_supported_message_parts(message: &Value) -> bool {
    let output = match message.get("output") {
        None | Some(Value::Null) => return true,
        Some(Value::Array(output)) => output,
        Some(_) => return false,
    };
    output.iter().all(|item| {
        let Some(kind) = item.get("type").and_then(Value::as_str) else {
            return false;
        };
        kind != "message"
            || item
                .get("content")
                .and_then(Value::as_array)
                .is_some_and(|parts| {
                    parts.iter().all(|part| {
                        let Some(part_kind) = part.get("type").and_then(Value::as_str) else {
                            return false;
                        };
                        part.get("text").is_none_or(Value::is_null) || part_kind == "output_text"
                    })
                })
    })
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
    if let Some(title) = openwebui_chat_title(response) {
        conversation.title = title.to_owned();
    }
    conversation
        .remote_mappings
        .insert(instance_id.to_owned(), remote_chat_id.to_owned());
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
        if role == MessageRole::Assistant {
            if !openwebui_output_matches_content(wire)
                && !openwebui_output_matches_content_on_import(wire)
            {
                return Err(OpenWebUiError::InconsistentMessageOutput(remote_id.clone()));
            }
            if !openwebui_output_has_supported_message_parts(wire) {
                return Err(OpenWebUiError::UnsupportedMessageOutput(remote_id.clone()));
            }
        }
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
        if let Some(done) = wire.get("done").and_then(Value::as_bool) {
            metadata.insert("openwebui.incomplete".to_owned(), (!done).to_string());
        }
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
        let existing_attachments = conversation
            .messages
            .iter()
            .find(|message| message.id == local_id && message.role == MessageRole::User)
            .into_iter()
            .flat_map(|message| message.content_blocks.iter())
            .filter_map(|block| match block {
                ContentBlock::Attachment(attachment) => Some(attachment.clone()),
                _ => None,
            })
            .collect::<Vec<TextAttachment>>();
        let mut imported_text = content.to_owned();
        for attachment in existing_attachments.iter().rev() {
            let marker = format!("[Attachment: {}]\n{}", attachment.name, attachment.contents);
            let separated_marker = format!("\n\n{marker}");
            if let Some(prefix) = imported_text.strip_suffix(&separated_marker) {
                imported_text = prefix.to_owned();
            } else if let Some(prefix) = imported_text.strip_suffix(&marker) {
                imported_text = prefix.to_owned();
            }
        }
        let mut content_blocks = if role == MessageRole::Assistant {
            extract_openwebui_output_blocks(wire).unwrap_or_default()
        } else {
            Vec::new()
        };
        let has_text = content_blocks
            .iter()
            .any(|block| matches!(block, ContentBlock::Text(_)));
        if content_blocks.is_empty() || (!has_text && !imported_text.is_empty()) {
            content_blocks.push(ContentBlock::Text(imported_text));
        }
        content_blocks.extend(
            existing_attachments
                .into_iter()
                .map(ContentBlock::Attachment),
        );
        content_blocks.extend(
            extract_search_sources(wire)
                .into_iter()
                .map(ContentBlock::Source),
        );
        let existing_model = conversation
            .messages
            .iter()
            .find(|message| message.id == local_id)
            .and_then(|message| {
                (role == MessageRole::User || wire.get("model").and_then(Value::as_str).is_none())
                    .then(|| message.model.clone())
                    .flatten()
            });
        imported_messages.push(conversation_model::Message {
            id: local_id,
            parent_id,
            role,
            timestamp_ms,
            provider: conversation
                .messages
                .iter()
                .find(|message| message.id == local_id)
                .and_then(|message| message.provider.clone()),
            model: existing_model
                .or_else(|| wire.get("model").and_then(Value::as_str).map(str::to_owned)),
            content_blocks,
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

#[cfg(test)]
mod search_capability_tests {
    #[test]
    fn import_tolerates_openwebui_content_shapes_next_to_output() {
        use super::openwebui_output_matches_content_on_import as lenient;
        use serde_json::json;
        let output = json!([
            {"type": "reasoning", "content": [{"type": "output_text", "text": "thinking"}]},
            {"type": "message", "content": [{"type": "output_text", "text": "Answer."}]}
        ]);
        let wrapped = "<details type=\"reasoning\" done=\"true\">\n<summary>Thought</summary>\n&gt; thinking\n</details>\nAnswer.";
        assert!(lenient(&json!({"content": wrapped, "output": output})));
        assert!(lenient(&json!({"content": "", "output": output})));
        assert!(!lenient(
            &json!({"content": "Something else.", "output": output})
        ));
        assert!(!lenient(
            &json!({"content": "Answer.", "output": "not-an-array"})
        ));
    }

    use super::resolve_web_search_capability;

    #[test]
    fn effective_user_permission_overrides_the_public_config_flag() {
        assert_eq!(
            resolve_web_search_capability(Some(false), Some(true)),
            Some(true)
        );
        assert_eq!(
            resolve_web_search_capability(Some(true), Some(false)),
            Some(false)
        );
    }

    #[test]
    fn disabled_public_config_without_permission_data_remains_unknown() {
        assert_eq!(resolve_web_search_capability(Some(false), None), None);
    }

    #[test]
    fn enabled_public_config_without_permission_data_remains_available() {
        assert_eq!(resolve_web_search_capability(Some(true), None), Some(true));
    }
}
