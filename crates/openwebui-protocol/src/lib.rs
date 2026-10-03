use omarchy_owui_secret_storage::SecretValue;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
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
    #[error("Open WebUI model response did not contain a model list")]
    MissingModels,
    #[error("Open WebUI model response contained an entry without an id")]
    MissingModelId,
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
