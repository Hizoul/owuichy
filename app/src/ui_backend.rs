use conversation_model::{ContentBlock, ConversationId, Message, MessageRole};
use core::pin::Pin;
use cxx_qt::Threading;
use cxx_qt_lib::{QString, QStringList};
use futures_util::StreamExt;
use omarchy_owui_app_core::{database_path, AppCore};
use omarchy_owui_secret_storage::SecretValue;
use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, status)]
        #[qproperty(bool, busy)]
        #[qproperty(QStringList, conversation_titles)]
        #[qproperty(QStringList, conversation_ids)]
        #[qproperty(QStringList, message_lines)]
        #[qproperty(QString, streaming_text)]
        #[qproperty(QStringList, model_names)]
        #[qproperty(QString, selected_model)]
        #[qproperty(QString, active_conversation_id)]
        #[qproperty(QString, active_profile_id)]
        #[qproperty(QString, provider_name)]
        #[qproperty(QString, provider_base_url)]
        type AppBackend = super::AppBackendRust;

        #[qinvokable]
        #[cxx_name = "loadConversations"]
        fn load_conversations(self: Pin<&mut AppBackend>);

        #[qinvokable]
        #[cxx_name = "createConversation"]
        fn create_conversation(self: Pin<&mut AppBackend>, title: QString);

        #[qinvokable]
        #[cxx_name = "selectConversation"]
        fn select_conversation(self: Pin<&mut AppBackend>, conversation_id: QString);

        #[qinvokable]
        #[cxx_name = "saveProviderProfile"]
        fn save_provider_profile(
            self: Pin<&mut AppBackend>,
            name: QString,
            base_url: QString,
            default_model: QString,
            api_key: QString,
        );

        #[qinvokable]
        #[cxx_name = "sendMessage"]
        fn send_message(self: Pin<&mut AppBackend>, text: QString);
    }

    impl cxx_qt::Threading for AppBackend {}
}

pub struct AppBackendRust {
    status: QString,
    busy: bool,
    conversation_titles: QStringList,
    conversation_ids: QStringList,
    message_lines: QStringList,
    streaming_text: QString,
    model_names: QStringList,
    selected_model: QString,
    active_conversation_id: QString,
    active_profile_id: QString,
    provider_name: QString,
    provider_base_url: QString,
}

impl Default for AppBackendRust {
    fn default() -> Self {
        Self {
            status: QString::from("Loading local history…"),
            busy: false,
            conversation_titles: QStringList::default(),
            conversation_ids: QStringList::default(),
            message_lines: QStringList::default(),
            streaming_text: QString::default(),
            model_names: QStringList::default(),
            selected_model: QString::from("nemotron-3-nano:30b-cloud"),
            active_conversation_id: QString::default(),
            active_profile_id: QString::default(),
            provider_name: QString::from("Ollama Cloud"),
            provider_base_url: QString::from("https://ollama.com/v1"),
        }
    }
}

impl qobject::AppBackend {
    pub fn load_conversations(mut self: Pin<&mut Self>) {
        if *self.busy() {
            return;
        }
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Loading local history…"));
        let qt_thread = self.qt_thread();

        thread::spawn(move || {
            let loaded = (|| {
                let path = database_file()?;
                let app = AppCore::open(path).map_err(|error| error.to_string())?;
                let conversations = app
                    .list_conversations(200)
                    .map_err(|error| error.to_string())?;
                let profiles = app
                    .list_provider_profiles()
                    .map_err(|error| error.to_string())?;
                let titles = conversations
                    .iter()
                    .map(|conversation| conversation.title.clone())
                    .collect::<Vec<_>>();
                let ids = conversations
                    .iter()
                    .map(|conversation| conversation.id.to_string())
                    .collect::<Vec<_>>();
                Ok::<_, String>((app, titles, ids, profiles.into_iter().next()))
            })();

            let (app, titles, ids, profile) = match loaded {
                Ok(loaded) => loaded,
                Err(error) => {
                    let _ = qt_thread.queue(move |mut backend| {
                        backend.as_mut().set_busy(false);
                        backend.as_mut().set_status(QString::from(error.as_str()));
                    });
                    return;
                }
            };

            let profile_for_ui = profile.clone();
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                backend
                    .as_mut()
                    .set_conversation_titles(to_qstring_list(titles));
                backend.as_mut().set_conversation_ids(to_qstring_list(ids));
                if let Some(profile) = profile_for_ui {
                    let profile_id = profile.id.to_string();
                    let default_model = profile.default_model.unwrap_or_default();
                    backend
                        .as_mut()
                        .set_provider_name(QString::from(profile.name.as_str()));
                    backend
                        .as_mut()
                        .set_provider_base_url(QString::from(profile.base_url.as_str()));
                    backend
                        .as_mut()
                        .set_selected_model(QString::from(default_model.as_str()));
                    backend
                        .as_mut()
                        .set_active_profile_id(QString::from(profile_id.as_str()));
                    backend
                        .as_mut()
                        .set_status(QString::from("Local history ready; discovering models…"));
                } else {
                    backend
                        .as_mut()
                        .set_status(QString::from("Local history ready; configure a provider"));
                }
            });

            let Some(profile) = profile else {
                return;
            };
            let profile_id = profile.id;
            let discovery = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
                .and_then(|runtime| {
                    runtime
                        .block_on(app.discover_models(profile_id))
                        .map_err(|error| error.to_string())
                });
            let (model_names, selected_model, status) = match discovery {
                Ok(models) => {
                    let model_names = models.into_iter().map(|model| model.id).collect::<Vec<_>>();
                    let saved_model = profile.default_model.unwrap_or_default();
                    let selected_model = if model_names.contains(&saved_model) {
                        saved_model
                    } else {
                        model_names.first().cloned().unwrap_or(saved_model)
                    };
                    let status = if model_names.is_empty() {
                        "No models found at provider endpoint".to_owned()
                    } else {
                        format!("{} models discovered", model_names.len())
                    };
                    (model_names, selected_model, status)
                }
                Err(error) => (
                    Vec::new(),
                    profile.default_model.unwrap_or_default(),
                    format!("Model discovery failed: {error}"),
                ),
            };
            let _ = qt_thread.queue(move |mut backend| {
                backend
                    .as_mut()
                    .set_model_names(to_qstring_list(model_names));
                backend
                    .as_mut()
                    .set_selected_model(QString::from(selected_model.as_str()));
                backend.as_mut().set_status(QString::from(status.as_str()));
            });
        });
    }

    pub fn create_conversation(mut self: Pin<&mut Self>, title: QString) {
        if *self.busy() {
            return;
        }
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Creating conversation…"));
        let qt_thread = self.qt_thread();
        let title = title.to_string();

        thread::spawn(move || {
            let result = (|| {
                let path = database_file()?;
                let mut app = AppCore::open(path).map_err(|error| error.to_string())?;
                let conversation = app
                    .create_conversation(title)
                    .map_err(|error| error.to_string())?;
                let summaries = app
                    .list_conversations(200)
                    .map_err(|error| error.to_string())?;
                let titles = summaries
                    .iter()
                    .map(|summary| summary.title.clone())
                    .collect::<Vec<_>>();
                let ids = summaries
                    .iter()
                    .map(|summary| summary.id.to_string())
                    .collect::<Vec<_>>();
                Ok::<_, String>((conversation.id.to_string(), titles, ids))
            })();

            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok((conversation_id, titles, ids)) => {
                        backend
                            .as_mut()
                            .set_conversation_titles(to_qstring_list(titles));
                        backend.as_mut().set_conversation_ids(to_qstring_list(ids));
                        backend
                            .as_mut()
                            .set_active_conversation_id(QString::from(conversation_id.as_str()));
                        backend.as_mut().set_message_lines(QStringList::default());
                        backend
                            .as_mut()
                            .set_status(QString::from("Conversation created"));
                        if std::env::var_os("OMARCHY_OWUI_SMOKE_TEST").is_some() {
                            println!("LOCAL_HISTORY_READY");
                        }
                    }
                    Err(error) => backend.as_mut().set_status(QString::from(error.as_str())),
                }
            });
        });
    }

    pub fn select_conversation(mut self: Pin<&mut Self>, conversation_id: QString) {
        if *self.busy() {
            return;
        }
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Loading conversation…"));
        let qt_thread = self.qt_thread();
        let conversation_id = conversation_id.to_string();

        thread::spawn(move || {
            let result = (|| {
                let uuid = Uuid::parse_str(&conversation_id).map_err(|error| error.to_string())?;
                let path = database_file()?;
                let app = AppCore::open(path).map_err(|error| error.to_string())?;
                let conversation = app
                    .load_conversation(ConversationId(uuid))
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| "conversation not found".to_owned())?;
                let lines = conversation
                    .messages
                    .iter()
                    .map(render_message)
                    .collect::<Vec<_>>();
                Ok::<_, String>((conversation_id, lines))
            })();

            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok((conversation_id, lines)) => {
                        backend
                            .as_mut()
                            .set_active_conversation_id(QString::from(conversation_id.as_str()));
                        backend.as_mut().set_message_lines(to_qstring_list(lines));
                        backend.as_mut().set_status(QString::from("Ready"));
                    }
                    Err(error) => backend.as_mut().set_status(QString::from(error.as_str())),
                }
            });
        });
    }

    pub fn send_message(mut self: Pin<&mut Self>, text: QString) {
        let text = text.to_string();
        if *self.busy() || text.trim().is_empty() {
            return;
        }
        let conversation_id = self.active_conversation_id().to_string();
        let profile_id = self.active_profile_id().to_string();
        if conversation_id.is_empty() || profile_id.is_empty() {
            self.as_mut()
                .set_status(QString::from("Select a conversation and provider"));
            return;
        }
        let selected_model = self.selected_model().to_string();
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Saving message and connecting…"));
        let qt_thread = self.qt_thread();

        thread::spawn(move || {
            let result = (|| {
                let conversation_uuid =
                    Uuid::parse_str(&conversation_id).map_err(|error| error.to_string())?;
                let profile_uuid =
                    Uuid::parse_str(&profile_id).map_err(|error| error.to_string())?;
                let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                let mut conversation = app
                    .load_conversation(ConversationId(conversation_uuid))
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| "conversation not found".to_owned())?;
                let user_parent = conversation.active_message_id;
                let user_message_id = app
                    .append_message(
                        &mut conversation,
                        user_parent,
                        MessageRole::User,
                        vec![ContentBlock::Text(text)],
                        None,
                        None,
                    )
                    .map_err(|error| error.to_string())?;
                let user_lines = conversation
                    .messages
                    .iter()
                    .map(render_message)
                    .collect::<Vec<_>>();
                let _ = qt_thread.queue(move |mut backend| {
                    backend
                        .as_mut()
                        .set_message_lines(to_qstring_list(user_lines));
                    backend
                        .as_mut()
                        .set_status(QString::from("Requesting direct completion…"));
                });

                let profile = app
                    .load_provider_profile(profile_uuid)
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| "provider profile not found".to_owned())?;
                let model = if selected_model.trim().is_empty() {
                    profile.default_model.unwrap_or_default()
                } else {
                    selected_model
                };
                if model.trim().is_empty() {
                    return Err("select a model before sending".to_owned());
                }
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| error.to_string())?;
                let mut stream = runtime
                    .block_on(app.stream_chat(profile_uuid, &model, &conversation))
                    .map_err(|error| error.to_string())?;
                let assistant_message_id = app
                    .append_message(
                        &mut conversation,
                        Some(user_message_id),
                        MessageRole::Assistant,
                        vec![ContentBlock::Text(String::new())],
                        Some("openai-compatible".into()),
                        Some(model),
                    )
                    .map_err(|error| error.to_string())?;
                let mut content = String::new();
                let mut reasoning = String::new();
                runtime.block_on(async {
                    while let Some(next) = stream.next().await {
                        let delta = next.map_err(|error| error.to_string())?;
                        let mut changed = false;
                        if let Some(text) = delta.content {
                            content.push_str(&text);
                            changed = true;
                        }
                        if let Some(text) = delta.reasoning {
                            reasoning.push_str(&text);
                            changed = true;
                        }
                        if changed {
                            let mut blocks = Vec::new();
                            if !reasoning.is_empty() {
                                blocks.push(ContentBlock::Reasoning(reasoning.clone()));
                            }
                            blocks.push(ContentBlock::Text(content.clone()));
                            app.update_message_content(
                                &mut conversation,
                                assistant_message_id,
                                blocks,
                                now_ms(),
                            )
                            .map_err(|error| error.to_string())?;
                            let partial = content.clone();
                            let _ = qt_thread.queue(move |mut backend| {
                                backend
                                    .as_mut()
                                    .set_streaming_text(QString::from(partial.as_str()));
                            });
                        }
                    }
                    Ok::<(), String>(())
                })?;

                Ok::<_, String>(
                    conversation
                        .messages
                        .iter()
                        .map(render_message)
                        .collect::<Vec<_>>(),
                )
            })();

            let smoke_test = std::env::var_os("OMARCHY_OWUI_SMOKE_TEST").is_some();
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok(lines) => {
                        backend.as_mut().set_message_lines(to_qstring_list(lines));
                        backend.as_mut().set_streaming_text(QString::default());
                        backend.as_mut().set_status(QString::from("Ready"));
                        if smoke_test {
                            println!("DIRECT_STREAM_READY");
                        }
                    }
                    Err(error) => backend.as_mut().set_status(QString::from(error.as_str())),
                }
            });
        });
    }

    pub fn save_provider_profile(
        mut self: Pin<&mut Self>,
        name: QString,
        base_url: QString,
        default_model: QString,
        api_key: QString,
    ) {
        if *self.busy() {
            return;
        }
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Saving provider profile…"));
        let qt_thread = self.qt_thread();
        let name = name.to_string();
        let base_url = effective_provider_base_url(base_url.to_string());
        let default_model = default_model.to_string();
        let api_key = api_key.to_string();
        let api_key = if api_key.is_empty() {
            None
        } else {
            Some(SecretValue::new(api_key))
        };

        thread::spawn(move || {
            let saved = (|| {
                let path = database_file()?;
                let mut app = AppCore::open(path).map_err(|error| error.to_string())?;
                let profile = app
                    .save_provider_profile(
                        name,
                        base_url,
                        (!default_model.trim().is_empty()).then_some(default_model),
                        api_key,
                    )
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>((app, profile))
            })();

            let (app, profile) = match saved {
                Ok(saved) => saved,
                Err(error) => {
                    let _ = qt_thread.queue(move |mut backend| {
                        backend.as_mut().set_busy(false);
                        backend.as_mut().set_status(QString::from(error.as_str()));
                    });
                    return;
                }
            };

            let profile_id = profile.id;
            let profile_id_text = profile_id.to_string();
            let profile_name = profile.name.clone();
            let profile_base_url = profile.base_url.clone();
            let selected_model = profile.default_model.clone().unwrap_or_default();
            let smoke_test = std::env::var_os("OMARCHY_OWUI_SMOKE_TEST").is_some();
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                backend
                    .as_mut()
                    .set_provider_name(QString::from(profile_name.as_str()));
                backend
                    .as_mut()
                    .set_provider_base_url(QString::from(profile_base_url.as_str()));
                backend
                    .as_mut()
                    .set_selected_model(QString::from(selected_model.as_str()));
                backend
                    .as_mut()
                    .set_active_profile_id(QString::from(profile_id_text.as_str()));
                backend
                    .as_mut()
                    .set_status(QString::from("Provider saved; discovering models…"));
                if smoke_test {
                    println!("PROFILE_CONFIG_READY");
                }
            });

            let discovery = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
                .and_then(|runtime| {
                    runtime
                        .block_on(app.discover_models(profile_id))
                        .map_err(|error| error.to_string())
                });
            let (model_names, status) = match discovery {
                Ok(models) => {
                    let model_names = models.into_iter().map(|model| model.id).collect::<Vec<_>>();
                    let selected_model = profile.default_model.unwrap_or_default();
                    let selected_model = if model_names.contains(&selected_model) {
                        selected_model
                    } else {
                        model_names.first().cloned().unwrap_or(selected_model)
                    };
                    (
                        model_names,
                        format!("Models discovered; selected {selected_model}"),
                    )
                }
                Err(error) => (
                    Vec::new(),
                    format!("Profile saved; model discovery failed: {error}"),
                ),
            };
            let _ = qt_thread.queue(move |mut backend| {
                backend
                    .as_mut()
                    .set_model_names(to_qstring_list(model_names));
                backend.as_mut().set_status(QString::from(status.as_str()));
            });
        });
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or_default()
}

#[cfg(debug_assertions)]
fn effective_provider_base_url(base_url: String) -> String {
    if std::env::var_os("OMARCHY_OWUI_SMOKE_TEST").is_some() {
        if let Ok(smoke_url) = std::env::var("OMARCHY_OWUI_SMOKE_BASE_URL") {
            return smoke_url;
        }
    }
    base_url
}

#[cfg(not(debug_assertions))]
fn effective_provider_base_url(base_url: String) -> String {
    base_url
}

fn database_file() -> Result<PathBuf, String> {
    let xdg_data_home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let path = database_path(xdg_data_home.as_deref(), home.as_deref())
        .map_err(|error| error.to_string())?;
    let parent = path
        .parent()
        .ok_or_else(|| "database path has no parent directory".to_owned())?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    Ok(path)
}

fn to_qstring_list(values: Vec<String>) -> QStringList {
    values
        .into_iter()
        .map(|value| QString::from(value.as_str()))
        .collect()
}

fn render_message(message: &Message) -> String {
    let role = match message.role {
        MessageRole::System => "System",
        MessageRole::User => "You",
        MessageRole::Assistant => "Assistant",
    };
    let content = message
        .content_blocks
        .iter()
        .map(|block| match block {
            ContentBlock::Text(text) | ContentBlock::Reasoning(text) => text.as_str(),
        })
        .collect::<String>();
    format!("{role}: {content}")
}
