use conversation_model::{
    ContentBlock, Conversation, GenerationRoute, GenerationState, MessageRole,
};
use futures_util::StreamExt;
use owuichy_app_core::AppCore;
use owuichy_openwebui_protocol::{
    openwebui_chat_title, to_openwebui_chat, OpenWebUiAuth, OpenWebUiClient, OpenWebUiError,
};
use owuichy_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use owuichy_storage::{SqliteRepository, SyncQueueState};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tokio::runtime::Builder;
use uuid::Uuid;

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct CredentialCleanup(CredentialId);

impl Drop for CredentialCleanup {
    fn drop(&mut self) {
        let _ = KeyringSecretStore.delete(self.0);
    }
}

struct RemoteChatCleanup {
    client: Arc<OpenWebUiClient>,
    base_url: String,
    list_api_key: Option<Arc<SecretValue>>,
    chat_id: Option<String>,
}

fn json_difference_paths(left: &Value, right: &Value) -> Vec<String> {
    fn collect(left: &Value, right: &Value, path: &str, differences: &mut Vec<String>) {
        match (left, right) {
            (Value::Object(left), Value::Object(right)) => {
                let mut keys = left.keys().chain(right.keys()).collect::<Vec<_>>();
                keys.sort();
                keys.dedup();
                for key in keys {
                    let child_path = format!("{path}/{key}");
                    match (left.get(key), right.get(key)) {
                        (Some(left), Some(right)) => collect(left, right, &child_path, differences),
                        _ => differences.push(child_path),
                    }
                }
            }
            _ if left != right => differences.push(path.to_owned()),
            _ => {}
        }
    }

    let mut differences = Vec::new();
    collect(left, right, "", &mut differences);
    differences
}

async fn delete_and_verify_chat(
    client: &OpenWebUiClient,
    base_url: &str,
    list_api_key: Option<&SecretValue>,
    chat_id: &str,
) -> Result<(), &'static str> {
    match client.delete_chat(chat_id).await {
        Ok(()) | Err(OpenWebUiError::HttpStatus { status: 404, .. }) => {}
        Err(_) => return Err("DELETE did not succeed or report absence"),
    }
    match client.get_chat(chat_id).await {
        Err(OpenWebUiError::HttpStatus { status: 404, .. }) => Ok(()),
        Ok(_) => Err("exact chat GET still succeeds after cleanup"),
        Err(OpenWebUiError::HttpStatus { status: 401, .. }) => {
            let Some(list_api_key) = list_api_key else {
                return Err(
                    "unauthorized GET cannot prove absence without an authenticated list key",
                );
            };
            verify_chat_absent_from_list(base_url, list_api_key, chat_id).await
        }
        Err(_) => Err("exact chat GET did not prove absence"),
    }
}

async fn verify_chat_absent_from_list(
    base_url: &str,
    api_key: &SecretValue,
    chat_id: &str,
) -> Result<(), &'static str> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| "could not build authenticated chat-list client")?;
    let endpoint = format!("{}/api/v1/chats/", base_url.trim_end_matches('/'));
    for page in 1..=1000 {
        let response = client
            .get(&endpoint)
            .bearer_auth(api_key.expose_secret())
            .query(&[
                ("page", page.to_string()),
                ("include_folders", "true".to_owned()),
                ("include_pinned", "true".to_owned()),
            ])
            .send()
            .await
            .map_err(|_| "authenticated chat-list request failed")?;
        if !response.status().is_success() {
            return Err("authenticated chat-list request was rejected");
        }
        let chats = response
            .json::<Vec<Value>>()
            .await
            .map_err(|_| "authenticated chat-list response was malformed")?;
        for chat in &chats {
            let Some(id) = chat.get("id").and_then(Value::as_str) else {
                return Err("authenticated chat-list entry lacked an ID");
            };
            if id == chat_id {
                return Err("exact disposable chat remains in the authenticated list");
            }
        }
        if chats.len() < 60 {
            return Ok(());
        }
    }
    Err("authenticated chat-list pagination exceeded its safety bound")
}

impl Drop for RemoteChatCleanup {
    fn drop(&mut self) {
        if let Some(chat_id) = self.chat_id.take() {
            let client = self.client.clone();
            let base_url = self.base_url.clone();
            let list_api_key = self.list_api_key.clone();
            let _ = std::thread::spawn(move || {
                if let Ok(runtime) = Builder::new_current_thread().enable_all().build() {
                    if let Err(reason) = runtime.block_on(delete_and_verify_chat(
                        &client,
                        &base_url,
                        list_api_key.as_deref(),
                        &chat_id,
                    )) {
                        eprintln!(
                            "cleanup could not verify disposable chat {chat_id} is absent: {reason}"
                        );
                    }
                }
            })
            .join();
        }
    }
}

#[tokio::test]
#[ignore = "requires OWUI_API_KEY or OWUI_USER/OWUI_PW, live network, and unlocked Secret Service"]
async fn live_upload_reads_back_exact_chat_then_deletes_only_its_probe() {
    if live_tests_disabled() {
        return;
    }
    let base_url =
        std::env::var("OWUI_BASE_URL").unwrap_or_else(|_| "https://chat.mmb2.click".to_owned());
    let api_key = std::env::var("OWUI_API_KEY")
        .ok()
        .filter(|key| !key.trim().is_empty());
    let auth = || match &api_key {
        Some(key) => OpenWebUiAuth::ApiKey(SecretValue::new(key.clone())),
        None => OpenWebUiAuth::Password {
            email: std::env::var("OWUI_USER")
                .expect("OWUI_USER must be provided without an API key"),
            password: SecretValue::new(
                std::env::var("OWUI_PW").expect("OWUI_PW must be provided without an API key"),
            ),
        },
    };
    let database_path =
        std::env::temp_dir().join(format!("omarchy-live-sync-{}.sqlite3", Uuid::new_v4()));
    let _database_cleanup = TemporaryDatabase(database_path.clone());
    let mut app = AppCore::open(&database_path).unwrap();
    let instance = app
        .save_openwebui_instance("Live sync acceptance probe", base_url.clone(), auth())
        .unwrap();
    let _credential_cleanup = CredentialCleanup(instance.credential_id);
    app.discover_openwebui_capabilities(instance.id)
        .await
        .unwrap();
    let search_model = "nemotron-3-nano:30b";
    assert!(app
        .list_openwebui_instances()
        .unwrap()
        .iter()
        .find(|configured| configured.id == instance.id)
        .is_some_and(|configured| configured
            .model_ids
            .iter()
            .any(|model| model == search_model)));

    if let Ok(remote_chat_id) = std::env::var("OWUI_LIVE_IMPORT_CHAT_ID") {
        let imported = app
            .import_openwebui_chat(instance.id, &remote_chat_id)
            .await
            .unwrap();
        assert!(!imported.messages.is_empty());
        assert_eq!(
            imported.remote_mappings.get(&instance.id.to_string()),
            Some(&remote_chat_id)
        );
        assert!(imported.messages.iter().all(|message| message
            .remote_mappings
            .contains_key(&instance.id.to_string())));
    }

    let client = Arc::new(OpenWebUiClient::new(&base_url, auth()).unwrap());
    let mut cleanup = RemoteChatCleanup {
        client: client.clone(),
        base_url: base_url.clone(),
        list_api_key: api_key
            .as_ref()
            .map(|key| Arc::new(SecretValue::new(key.clone()))),
        chat_id: None,
    };
    let mut conversation = app.create_conversation("New conversation").unwrap();
    app.append_message(
        &mut conversation,
        None,
        MessageRole::User,
        vec![ContentBlock::Text(
            "Disposable sync probe; safe to delete.".into(),
        )],
        None,
        None,
    )
    .unwrap();
    let user_message_id = conversation.active_message_id;
    app.append_message(
        &mut conversation,
        user_message_id,
        MessageRole::Assistant,
        vec![ContentBlock::Text("Readback verification response.".into())],
        Some("acceptance-probe".into()),
        Some("acceptance-probe".into()),
    )
    .unwrap();
    let local_id = conversation.id;
    let conversation = app
        .attach_conversation_to_instance(local_id, instance.id)
        .unwrap();
    let queue = app
        .process_next_openwebui_sync(instance.id, 30_000)
        .await
        .unwrap()
        .expect("queued sync item should be processed");
    let stored = app.load_conversation(local_id).unwrap().unwrap();
    let remote_chat_id = stored.remote_mappings[&instance.id.to_string()].clone();
    cleanup.chat_id = Some(remote_chat_id.clone());
    let remote = client.get_chat(&remote_chat_id).await.unwrap();

    assert_eq!(queue.state, SyncQueueState::Completed);
    assert_eq!(stored.messages.len(), 2);
    assert_eq!(remote["id"], remote_chat_id);
    assert_eq!(remote["chat"]["title"], conversation.title);
    assert_eq!(
        remote["chat"]["history"]["currentId"],
        stored.messages[1].remote_mappings[&instance.id.to_string()]
    );
    assert_eq!(
        remote["chat"]["history"]["messages"]
            [stored.messages[0].remote_mappings[&instance.id.to_string()].as_str()]["content"],
        "Disposable sync probe; safe to delete."
    );
    assert_eq!(
        remote["chat"]["history"]["messages"]
            [stored.messages[1].remote_mappings[&instance.id.to_string()].as_str()]["content"],
        "Readback verification response."
    );

    let mut live_conversation = app.load_conversation(local_id).unwrap().unwrap();
    let search_prompt = "Search the web for the latest Rust release and cite a source.";
    let search_parent = live_conversation.active_message_id;
    let search_user_id = app
        .append_message(
            &mut live_conversation,
            search_parent,
            MessageRole::User,
            vec![ContentBlock::Text(search_prompt.into())],
            None,
            None,
        )
        .unwrap();
    let remote_assistant_id = Uuid::new_v4();
    let session_id = Uuid::new_v4();
    let assistant_message_id = app
        .append_openwebui_assistant_placeholder(
            &mut live_conversation,
            Some(search_user_id),
            instance.id,
            remote_assistant_id,
        )
        .unwrap();
    let request_messages = live_conversation
        .messages
        .iter()
        .filter_map(|message| {
            let role = match message.role {
                MessageRole::System => "system",
                MessageRole::User => "user",
                MessageRole::Assistant => "assistant",
            };
            let content = message
                .content_blocks
                .iter()
                .filter_map(|block| match block {
                    ContentBlock::Text(text) => Some(text.as_str()),
                    ContentBlock::Reasoning(_)
                    | ContentBlock::Source(_)
                    | ContentBlock::Attachment(_) => None,
                })
                .collect::<String>();
            if role == "assistant" && content.is_empty() {
                None
            } else {
                Some(json!({"role": role, "content": content}))
            }
        })
        .collect();
    let mut stream = app
        .start_openwebui_search(
            instance.id,
            local_id,
            search_model,
            remote_assistant_id,
            session_id,
            request_messages,
        )
        .await
        .unwrap();
    live_conversation = app.load_conversation(local_id).unwrap().unwrap();
    let mut search_answer = String::new();
    let mut parsed_delta_count = 0_usize;
    while let Some(delta) = stream.next().await {
        let delta = match delta {
            Ok(delta) => delta,
            Err(error) => {
                let remote_shape = client
                    .get_chat(&remote_chat_id)
                    .await
                    .ok()
                    .map(|remote| {
                        let messages = remote
                            .pointer("/chat/history/messages")
                            .and_then(serde_json::Value::as_object);
                        let message_shapes = messages
                            .map(|messages| {
                                messages
                                    .iter()
                                    .map(|(id, message)| {
                                        let content = message.get("content");
                                        let content_shape = if content.is_some_and(serde_json::Value::is_string) {
                                            "text"
                                        } else if content.is_some_and(serde_json::Value::is_null) {
                                            "null"
                                        } else {
                                            "other"
                                        };
                                        format!(
                                            "{id}:role={},content={content_shape},done={},sources={},output={}",
                                            message["role"].as_str().unwrap_or("?"),
                                            message["done"].as_bool().map_or("?", |done| if done { "true" } else { "false" }),
                                            message["sources"].as_array().map_or(0, Vec::len),
                                            message["output"].as_array().map_or(0, Vec::len),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        format!(
                            "active={:?}; messages=[{}]",
                            remote.pointer("/chat/history/currentId"),
                            message_shapes.join(",")
                        )
                    })
                    .unwrap_or_else(|| "remote metadata unavailable".to_owned());
                panic!("Search stream failed: {error}; {remote_shape}");
            }
        };
        parsed_delta_count += 1;
        if let Some(text) = delta.content {
            search_answer.push_str(&text);
            app.update_openwebui_assistant_content(
                &mut live_conversation,
                assistant_message_id,
                instance.id,
                search_answer.clone(),
            )
            .unwrap();
        }
    }
    app.complete_openwebui_assistant_placeholder(
        &mut live_conversation,
        assistant_message_id,
        instance.id,
    )
    .unwrap();
    let imported_search = app
        .import_openwebui_chat(instance.id, &remote_chat_id)
        .await
        .unwrap();
    let imported_assistant = imported_search
        .messages
        .iter()
        .find(|message| message.id == assistant_message_id)
        .unwrap();
    assert_eq!(
        imported_search.active_message_id,
        Some(assistant_message_id)
    );
    assert_eq!(imported_assistant.parent_id, Some(search_user_id));
    let remote_answer_chars = imported_assistant
        .content_blocks
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text(text) | ContentBlock::Reasoning(text) => Some(text.len()),
            ContentBlock::Source(_) | ContentBlock::Attachment(_) => None,
        })
        .sum::<usize>();
    let source_count = imported_assistant
        .content_blocks
        .iter()
        .filter(|block| matches!(block, ContentBlock::Source(_)))
        .count();
    assert!(
        !search_answer.trim().is_empty(),
        "live Search stream had {parsed_delta_count} deltas; remote readback has {remote_answer_chars} answer bytes and {source_count} normalized sources"
    );
    assert!(
        parsed_delta_count > 1,
        "expected incremental Search updates, got {parsed_delta_count} delta(s)"
    );
    assert!(imported_assistant
        .content_blocks
        .iter()
        .any(|block| { matches!(block, ContentBlock::Source(source) if !source.url.is_empty()) }));

    let mut generated_title = None;
    for _ in 0..30 {
        let remote = client.get_chat(&remote_chat_id).await.unwrap();
        if let Some(title) = openwebui_chat_title(&remote) {
            if title != "New conversation" {
                generated_title = Some(title.to_owned());
                break;
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let generated_title = generated_title.expect("Open WebUI should generate a chat title");
    let title_before_refresh = app.load_conversation(local_id).unwrap().unwrap().title;
    let refreshed_title = app
        .refresh_openwebui_conversation_title(instance.id, local_id)
        .await
        .unwrap();
    if title_before_refresh == "New conversation" {
        assert_eq!(refreshed_title.as_deref(), Some(generated_title.as_str()));
    } else {
        assert_eq!(title_before_refresh, generated_title);
        assert_eq!(refreshed_title, None);
    }
    assert_eq!(
        app.load_conversation(local_id).unwrap().unwrap().title,
        generated_title
    );

    app.rename_conversation(local_id, "Live rename acceptance probe")
        .unwrap();
    let rename_queue = app
        .process_next_openwebui_sync(instance.id, 30_000)
        .await
        .unwrap()
        .expect("rename should enqueue a sync update");
    let renamed_local = app.load_conversation(local_id).unwrap().unwrap();
    let renamed_remote = client.get_chat(&remote_chat_id).await.unwrap();
    if rename_queue.state != SyncQueueState::Completed {
        let repository = SqliteRepository::open(&database_path).unwrap();
        let (base_json, base_observed_at_ms) = repository
            .load_sync_base(&instance.id.to_string(), local_id)
            .unwrap()
            .expect("mapped probe should have a saved sync base");
        let base: Value = serde_json::from_str(&base_json).unwrap();
        eprintln!(
            "rename diagnostic: state={:?} error={:?} base_observed_at_ms={} base_title={:?} remote_title={:?} changed_paths={:?}",
            rename_queue.state,
            rename_queue.last_error,
            base_observed_at_ms,
            openwebui_chat_title(&base),
            openwebui_chat_title(&renamed_remote),
            json_difference_paths(&base, &renamed_remote),
        );
    }
    assert_eq!(rename_queue.state, SyncQueueState::Completed);
    assert_eq!(renamed_local.title, "Live rename acceptance probe");
    assert_eq!(
        openwebui_chat_title(&renamed_remote),
        Some("Live rename acceptance probe")
    );
    assert_eq!(
        app.refresh_openwebui_conversation_title(instance.id, local_id)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        app.load_conversation(local_id).unwrap().unwrap().title,
        "Live rename acceptance probe"
    );

    let mut ordinary_conversation = app.load_conversation(local_id).unwrap().unwrap();
    let ordinary_prompt = "Summarize the previous answer in one short sentence.";
    let ordinary_parent = ordinary_conversation.active_message_id;
    let ordinary_user_id = app
        .append_message(
            &mut ordinary_conversation,
            ordinary_parent,
            MessageRole::User,
            vec![ContentBlock::Text(ordinary_prompt.into())],
            None,
            None,
        )
        .unwrap();
    let ordinary_remote_assistant_id = Uuid::new_v4();
    let ordinary_session_id = Uuid::new_v4();
    let ordinary_assistant_id = app
        .append_openwebui_assistant_placeholder(
            &mut ordinary_conversation,
            Some(ordinary_user_id),
            instance.id,
            ordinary_remote_assistant_id,
        )
        .unwrap();
    let ordinary_messages = ordinary_conversation
        .messages
        .iter()
        .filter_map(|message| {
            let role = match message.role {
                MessageRole::System => "system",
                MessageRole::User => "user",
                MessageRole::Assistant => "assistant",
            };
            let content = message
                .content_blocks
                .iter()
                .filter_map(|block| match block {
                    ContentBlock::Text(text) => Some(text.as_str()),
                    ContentBlock::Reasoning(_)
                    | ContentBlock::Source(_)
                    | ContentBlock::Attachment(_) => None,
                })
                .collect::<String>();
            if role == "assistant" && content.is_empty() {
                None
            } else {
                Some(serde_json::json!({"role":role,"content":content}))
            }
        })
        .collect();
    let mut ordinary_stream = app
        .start_openwebui_chat(
            instance.id,
            local_id,
            search_model,
            ordinary_remote_assistant_id,
            ordinary_session_id,
            ordinary_messages,
        )
        .await
        .unwrap();
    ordinary_conversation = app.load_conversation(local_id).unwrap().unwrap();
    let mut ordinary_answer = String::new();
    while let Some(delta) = ordinary_stream.next().await {
        let delta = delta.unwrap();
        if let Some(text) = delta.content {
            if delta.replace {
                ordinary_answer = text;
            } else {
                ordinary_answer.push_str(&text);
            }
            app.update_openwebui_assistant_content(
                &mut ordinary_conversation,
                ordinary_assistant_id,
                instance.id,
                ordinary_answer.clone(),
            )
            .unwrap();
        }
    }
    assert!(!ordinary_answer.trim().is_empty());
    let remote_after_completion = client.get_chat(&remote_chat_id).await.unwrap();
    let ordinary_parent_remote_id = ordinary_conversation
        .messages
        .iter()
        .find(|message| message.id == ordinary_user_id)
        .unwrap()
        .remote_mappings[&instance.id.to_string()]
        .clone();
    assert_eq!(
        remote_after_completion["chat"]["history"]["messages"]
            [ordinary_remote_assistant_id.to_string()]["parentId"],
        ordinary_parent_remote_id,
        "the remote active assistant must remain linked to its user prompt"
    );
    app.complete_openwebui_assistant_placeholder(
        &mut ordinary_conversation,
        ordinary_assistant_id,
        instance.id,
    )
    .unwrap();
    let ordinary_imported = app
        .import_openwebui_chat(instance.id, &remote_chat_id)
        .await
        .unwrap();
    assert_eq!(
        ordinary_imported.active_message_id,
        Some(ordinary_assistant_id)
    );
    assert_eq!(
        ordinary_imported
            .messages
            .iter()
            .find(|message| message.id == ordinary_assistant_id)
            .unwrap()
            .parent_id,
        Some(ordinary_user_id)
    );
    assert_eq!(
        ordinary_imported
            .messages
            .iter()
            .find(|message| message.id == ordinary_user_id)
            .unwrap()
            .parent_id,
        Some(assistant_message_id)
    );
    let retained_local_turns = ordinary_imported
        .messages
        .iter()
        .filter_map(|message| {
            message.content_blocks.iter().find_map(|block| match block {
                ContentBlock::Text(text) if !text.trim().is_empty() => Some(text.as_str()),
                _ => None,
            })
        })
        .collect::<Vec<_>>();
    assert!(retained_local_turns
        .iter()
        .any(|text| text == &search_prompt));
    assert!(retained_local_turns
        .iter()
        .any(|text| text == &ordinary_prompt));
    for retained_assistant_id in [assistant_message_id, ordinary_assistant_id] {
        let assistant = ordinary_imported
            .messages
            .iter()
            .find(|message| message.id == retained_assistant_id)
            .expect("both assistant turns should remain in local history");
        assert!(assistant
            .content_blocks
            .iter()
            .any(|block| { matches!(block, ContentBlock::Text(text) if !text.trim().is_empty()) }));
    }
    let remote_after_ordinary = client.get_chat(&remote_chat_id).await.unwrap();
    let retained_remote_turns = remote_after_ordinary
        .pointer("/chat/history/messages")
        .and_then(serde_json::Value::as_object)
        .expect("remote chat should retain its message tree")
        .values()
        .filter_map(|message| message.get("content").and_then(serde_json::Value::as_str))
        .collect::<Vec<_>>();
    assert!(retained_remote_turns
        .iter()
        .any(|text| text.contains(search_prompt)));
    assert!(retained_remote_turns
        .iter()
        .any(|text| text.contains(ordinary_prompt)));
    let remote_messages = remote_after_ordinary
        .pointer("/chat/history/messages")
        .and_then(serde_json::Value::as_object)
        .expect("remote chat should retain its message tree");
    let search_user_remote_id = &ordinary_imported
        .messages
        .iter()
        .find(|message| message.id == search_user_id)
        .unwrap()
        .remote_mappings[&instance.id.to_string()];
    assert_eq!(
        remote_messages[&remote_assistant_id.to_string()]["parentId"],
        *search_user_remote_id
    );
    assert_eq!(
        remote_messages[&ordinary_parent_remote_id]["parentId"],
        remote_assistant_id.to_string()
    );
    for retained_assistant_id in [assistant_message_id, ordinary_assistant_id] {
        let assistant = ordinary_imported
            .messages
            .iter()
            .find(|message| message.id == retained_assistant_id)
            .unwrap();
        let remote_id = &assistant.remote_mappings[&instance.id.to_string()];
        let remote_assistant = &remote_messages[remote_id];
        assert_eq!(remote_assistant["role"], "assistant");
        assert!(remote_assistant["content"]
            .as_str()
            .is_some_and(|text| !text.trim().is_empty()));
    }
    let ordinary_assistant = ordinary_imported
        .messages
        .iter()
        .find(|message| message.id == ordinary_assistant_id)
        .unwrap();
    assert!(ordinary_assistant
        .content_blocks
        .iter()
        .any(|block| { matches!(block, ContentBlock::Text(text) if !text.trim().is_empty()) }));

    let mut cancellation_conversation = ordinary_imported.clone();
    let cancellation_prompt = "Search the web for recent Rust async runtime developments, compare several sources, and write a detailed 1200-word analysis.";
    let cancellation_parent = cancellation_conversation.active_message_id;
    let cancellation_user_id = app
        .append_message(
            &mut cancellation_conversation,
            cancellation_parent,
            MessageRole::User,
            vec![ContentBlock::Text(cancellation_prompt.into())],
            None,
            None,
        )
        .unwrap();
    let cancellation_remote_assistant_id = Uuid::new_v4();
    let cancellation_assistant_id = app
        .append_openwebui_assistant_placeholder(
            &mut cancellation_conversation,
            Some(cancellation_user_id),
            instance.id,
            cancellation_remote_assistant_id,
        )
        .unwrap();
    let cancellation_session_id = Uuid::new_v4();
    let cancellation_stream = app
        .start_openwebui_search(
            instance.id,
            local_id,
            search_model,
            cancellation_remote_assistant_id,
            cancellation_session_id,
            vec![json!({"role":"user","content":cancellation_prompt})],
        )
        .await
        .unwrap();
    let active_before_stop = client.list_chat_task_ids(&remote_chat_id).await.unwrap();
    assert!(
        !active_before_stop.is_empty(),
        "the long disposable Search turn should still be active before Stop"
    );
    assert!(app
        .stop_openwebui_chat_task(instance.id, local_id)
        .await
        .unwrap());
    assert!(client
        .list_chat_task_ids(&remote_chat_id)
        .await
        .unwrap()
        .is_empty());
    drop(cancellation_stream);
    let mut cancellation_imported = app
        .import_openwebui_chat(instance.id, &remote_chat_id)
        .await
        .unwrap();
    app.complete_openwebui_assistant_placeholder(
        &mut cancellation_imported,
        cancellation_assistant_id,
        instance.id,
    )
    .unwrap();

    delete_and_verify_chat(
        &client,
        &base_url,
        cleanup.list_api_key.as_deref(),
        &remote_chat_id,
    )
    .await
    .unwrap_or_else(|error| panic!("disposable chat cleanup failed: {error}"));
    cleanup.chat_id = None;
}

#[tokio::test]
#[ignore = "requires OWUI_API_KEY, live network, and unlocked Secret Service; creates/deletes one disposable chat"]
async fn live_recovered_openwebui_task_tracks_remote_activity() {
    if live_tests_disabled() {
        return;
    }
    let base_url =
        std::env::var("OWUI_BASE_URL").unwrap_or_else(|_| "https://chat.mmb2.click".to_owned());
    let api_key = std::env::var("OWUI_API_KEY")
        .ok()
        .filter(|key| !key.trim().is_empty())
        .expect("OWUI_API_KEY is required for exact-list cleanup verification");
    let auth = || OpenWebUiAuth::ApiKey(SecretValue::new(api_key.clone()));
    let database_path = std::env::temp_dir().join(format!(
        "omarchy-live-task-recovery-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _database_cleanup = TemporaryDatabase(database_path.clone());
    let mut app = AppCore::open(&database_path).unwrap();
    let instance = app
        .save_openwebui_instance("Live task recovery probe", base_url.clone(), auth())
        .unwrap();
    let _credential_cleanup = CredentialCleanup(instance.credential_id);
    app.discover_openwebui_capabilities(instance.id)
        .await
        .unwrap();
    let model = "nemotron-3-nano:30b";
    assert!(app
        .list_openwebui_instances()
        .unwrap()
        .iter()
        .find(|configured| configured.id == instance.id)
        .is_some_and(|configured| configured.model_ids.iter().any(|id| id == model)));

    let client = Arc::new(OpenWebUiClient::new(&base_url, auth()).unwrap());
    let list_api_key = Arc::new(SecretValue::new(api_key));
    let mut cleanup = RemoteChatCleanup {
        client: client.clone(),
        base_url: base_url.clone(),
        list_api_key: Some(list_api_key.clone()),
        chat_id: None,
    };
    let mut seed = Conversation::new("Disposable live task recovery probe");
    let seed_user = seed
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text(
                "Disposable task-recovery setup context.".into(),
            )],
            None,
            None,
        )
        .unwrap();
    let seed_assistant = seed
        .append_message(
            Some(seed_user),
            MessageRole::Assistant,
            vec![ContentBlock::Text("Ready.".into())],
            None,
            Some(model.into()),
        )
        .unwrap();
    let payload = to_openwebui_chat(
        &seed,
        model,
        &HashMap::from([
            (seed_user, Uuid::new_v4().to_string()),
            (seed_assistant, Uuid::new_v4().to_string()),
        ]),
    )
    .unwrap();
    let created = client.create_chat(&payload).await.unwrap();
    let remote_chat_id = created["id"]
        .as_str()
        .expect("created disposable chat ID")
        .to_owned();
    cleanup.chat_id = Some(remote_chat_id.clone());

    let imported = app
        .import_openwebui_chat(instance.id, &remote_chat_id)
        .await
        .unwrap();
    let local_id = imported.id;
    let mut conversation = app
        .attach_conversation_to_instance(local_id, instance.id)
        .unwrap();
    let initial_sync = app
        .process_next_openwebui_sync(instance.id, 30_000)
        .await
        .unwrap()
        .expect("imported chat policy change should be processed");
    assert_eq!(initial_sync.state, SyncQueueState::Completed);

    let prompt = "Search the web for recent Rust async runtime developments, compare several sources, and write a detailed 1200-word analysis.";
    let parent_id = conversation.active_message_id;
    let user_id = app
        .append_message(
            &mut conversation,
            parent_id,
            MessageRole::User,
            vec![ContentBlock::Text(prompt.into())],
            None,
            None,
        )
        .unwrap();
    let remote_assistant_id = Uuid::new_v4();
    let assistant_id = app
        .append_openwebui_assistant_placeholder(
            &mut conversation,
            Some(user_id),
            instance.id,
            remote_assistant_id,
        )
        .unwrap();
    app.start_generation(
        &mut conversation,
        assistant_id,
        GenerationRoute::OpenWebUi,
        "live-task-recovery-probe",
    )
    .unwrap();
    let request_messages = conversation
        .messages
        .iter()
        .filter_map(|message| {
            let role = match message.role {
                MessageRole::System => "system",
                MessageRole::User => "user",
                MessageRole::Assistant => "assistant",
            };
            let content = message
                .content_blocks
                .iter()
                .filter_map(|block| match block {
                    ContentBlock::Text(text) => Some(text.as_str()),
                    ContentBlock::Reasoning(_)
                    | ContentBlock::Source(_)
                    | ContentBlock::Attachment(_) => None,
                })
                .collect::<String>();
            if role == "assistant" && content.is_empty() {
                None
            } else {
                Some(json!({"role": role, "content": content}))
            }
        })
        .collect();
    let mut stream = app
        .start_openwebui_search(
            instance.id,
            local_id,
            model,
            remote_assistant_id,
            Uuid::new_v4(),
            request_messages,
        )
        .await
        .unwrap();
    assert!(
        !app.openwebui_chat_task_ids(instance.id, local_id)
            .await
            .unwrap()
            .is_empty(),
        "the live Open WebUI task should be active before local recovery"
    );

    let mut partial = String::new();
    let received_partial = tokio::time::timeout(Duration::from_secs(60), async {
        while let Some(delta) = stream.next().await {
            let delta = delta.expect("read the live task-recovery stream");
            if let Some(text) = delta.content {
                if delta.replace {
                    partial = text;
                } else {
                    partial.push_str(&text);
                }
                if !partial.trim().is_empty() {
                    return true;
                }
            }
        }
        false
    })
    .await
    .expect("live Open WebUI should emit partial content within 60 seconds");
    assert!(
        received_partial,
        "live task should produce partial assistant text"
    );
    app.update_openwebui_assistant_content(
        &mut conversation,
        assistant_id,
        instance.id,
        partial.clone(),
    )
    .unwrap();

    assert_eq!(app.recover_stale_generations(|_| false).unwrap(), 1);
    let active_reconciled = app
        .reconcile_openwebui_generation_tasks(instance.id, local_id)
        .await
        .unwrap();
    let active_assistant = active_reconciled
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .expect("interrupted live assistant remains in local history");
    assert_eq!(
        active_assistant.generation_state(),
        Some(GenerationState::Interrupted)
    );
    assert_eq!(
        active_assistant
            .metadata
            .get("generation.remote_task_status"),
        Some(&"active".to_owned())
    );
    assert_eq!(
        active_assistant.content_blocks,
        vec![ContentBlock::Text(partial.clone())]
    );

    assert!(
        app.stop_openwebui_chat_task(instance.id, local_id)
            .await
            .unwrap(),
        "Stop should stop the still-active live Open WebUI task"
    );
    assert!(client
        .list_chat_task_ids(&remote_chat_id)
        .await
        .unwrap()
        .is_empty());
    let inactive_reconciled = app
        .reconcile_openwebui_generation_tasks(instance.id, local_id)
        .await
        .unwrap();
    let inactive_assistant = inactive_reconciled
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .expect("stopped live assistant remains in local history");
    assert_eq!(
        inactive_assistant.generation_state(),
        Some(GenerationState::Interrupted)
    );
    assert_eq!(
        inactive_assistant
            .metadata
            .get("generation.remote_task_status"),
        Some(&"inactive".to_owned())
    );
    assert_eq!(
        inactive_assistant.content_blocks,
        vec![ContentBlock::Text(partial)]
    );
    drop(stream);

    delete_and_verify_chat(
        &client,
        &base_url,
        Some(list_api_key.as_ref()),
        &remote_chat_id,
    )
    .await
    .unwrap_or_else(|error| panic!("disposable task-recovery cleanup failed: {error}"));
    cleanup.chat_id = None;
}

#[tokio::test]
#[ignore = "requires OWUI_API_KEY and live network; creates and deletes one disposable chat"]
async fn live_chat_listing_and_deletion_readback_match_server_behavior() {
    if live_tests_disabled() {
        return;
    }
    let base_url =
        std::env::var("OWUI_BASE_URL").unwrap_or_else(|_| "https://chat.mmb2.click".to_owned());
    let api_key = std::env::var("OWUI_API_KEY").expect("OWUI_API_KEY is required");
    let client = Arc::new(
        OpenWebUiClient::new(
            &base_url,
            OpenWebUiAuth::ApiKey(SecretValue::new(api_key.clone())),
        )
        .unwrap(),
    );
    let mut conversation = Conversation::new(format!(
        "Disposable listing/deletion probe {}",
        Uuid::new_v4()
    ));
    conversation
        .append_message(
            None,
            MessageRole::User,
            vec![ContentBlock::Text(
                "Disposable API compatibility probe.".into(),
            )],
            None,
            None,
        )
        .unwrap();
    let payload = to_openwebui_chat(&conversation, "nemotron-3-nano:30b", &HashMap::new()).unwrap();
    let created = client.create_chat(&payload).await.unwrap();
    let chat_id = created["id"].as_str().expect("created chat ID").to_owned();
    let mut cleanup = RemoteChatCleanup {
        client: client.clone(),
        base_url: base_url.clone(),
        list_api_key: Some(Arc::new(SecretValue::new(api_key))),
        chat_id: Some(chat_id.clone()),
    };

    let listed = client.list_chats().await.unwrap();
    assert!(listed
        .iter()
        .any(|chat| chat.get("id").and_then(Value::as_str) == Some(&chat_id)));
    client.delete_chat(&chat_id).await.unwrap();
    let detail_lookup_confirmed_absence = match client.get_chat_if_exists(&chat_id).await {
        Ok(None) => true,
        Err(OpenWebUiError::HttpStatus { status: 401, .. }) => false,
        _ => panic!("post-delete chat lookup returned an unexpected result"),
    };
    let after_delete = client.list_chats().await.unwrap();
    assert!(!after_delete
        .iter()
        .any(|chat| chat.get("id").and_then(Value::as_str) == Some(&chat_id)));
    eprintln!(
        "disposable deletion readback: authenticated list absent; detail lookup confirmed absence={detail_lookup_confirmed_absence}"
    );
    cleanup.chat_id = None;
}

#[tokio::test]
#[ignore = "requires OWUI_API_KEY, live network, and unlocked Secret Service; creates and deletes one disposable chat"]
async fn live_mapped_chat_remote_edit_is_pulled_by_periodic_reconciliation() {
    if live_tests_disabled() {
        return;
    }
    let base_url =
        std::env::var("OWUI_BASE_URL").unwrap_or_else(|_| "https://chat.mmb2.click".to_owned());
    let api_key = std::env::var("OWUI_API_KEY").expect("OWUI_API_KEY is required");
    let auth = || OpenWebUiAuth::ApiKey(SecretValue::new(api_key.clone()));
    let client = Arc::new(OpenWebUiClient::new(&base_url, auth()).unwrap());
    let database_path =
        std::env::temp_dir().join(format!("omarchy-live-pull-{}.sqlite3", Uuid::new_v4()));
    let _database_cleanup = TemporaryDatabase(database_path.clone());
    let mut app = AppCore::open(&database_path).unwrap();
    let instance = app
        .save_openwebui_instance("Live mapped-pull probe", base_url.clone(), auth())
        .unwrap();
    let _credential_cleanup = CredentialCleanup(instance.credential_id);
    let mut cleanup = RemoteChatCleanup {
        client: client.clone(),
        base_url: base_url.clone(),
        list_api_key: Some(Arc::new(SecretValue::new(api_key.clone()))),
        chat_id: None,
    };

    let mut conversation = app
        .create_conversation(format!("Disposable mapped pull {}", Uuid::new_v4()))
        .unwrap();
    app.append_message(
        &mut conversation,
        None,
        MessageRole::User,
        vec![ContentBlock::Text("Original disposable message".into())],
        None,
        None,
    )
    .unwrap();
    let conversation_id = conversation.id;
    app.attach_conversation_to_instance(conversation_id, instance.id)
        .unwrap();
    let upload = app
        .process_next_openwebui_sync(instance.id, 30_000)
        .await
        .unwrap()
        .expect("the disposable conversation should upload");
    assert_eq!(upload.state, SyncQueueState::Completed);

    let before = app.load_conversation(conversation_id).unwrap().unwrap();
    let remote_chat_id = before.remote_mappings[&instance.id.to_string()].clone();
    cleanup.chat_id = Some(remote_chat_id.clone());
    let remote_user_id = before.messages[0].remote_mappings[&instance.id.to_string()].clone();
    let initial_remote = client.get_chat(&remote_chat_id).await.unwrap();
    assert_eq!(
        initial_remote["chat"]["history"]["messages"][&remote_user_id]["content"],
        "Original disposable message"
    );

    let externally_edited_content = "Remote edit made by the live REST probe";
    let mut edited_chat = initial_remote["chat"].clone();
    edited_chat["history"]["messages"][&remote_user_id]["content"] =
        json!(externally_edited_content);
    client
        .update_chat(&remote_chat_id, &json!({"chat": edited_chat}))
        .await
        .unwrap();
    let remote_after_edit = client.get_chat(&remote_chat_id).await.unwrap();
    assert_eq!(
        remote_after_edit["chat"]["history"]["messages"][&remote_user_id]["content"],
        externally_edited_content
    );

    let reconciled = app.reconcile_openwebui_chats(instance.id).await.unwrap();
    let after = app.load_conversation(conversation_id).unwrap().unwrap();
    let repository = SqliteRepository::open(&database_path).unwrap();
    let base = repository
        .load_sync_base(&instance.id.to_string(), conversation_id)
        .unwrap()
        .unwrap();
    let base_value: Value = serde_json::from_str(&base.0).unwrap();

    assert!(reconciled.iter().any(|item| item.id == conversation_id));
    assert_eq!(after.messages.len(), before.messages.len());
    assert_eq!(after.messages[0].id, before.messages[0].id);
    assert_eq!(
        after.messages[0].content_blocks,
        vec![ContentBlock::Text(externally_edited_content.into())]
    );
    assert_eq!(
        after.remote_mappings[&instance.id.to_string()],
        remote_chat_id
    );
    assert_eq!(base_value, remote_after_edit);

    client.delete_chat(&remote_chat_id).await.unwrap();
    let chats_after_cleanup = client.list_chats().await.unwrap();
    assert!(!chats_after_cleanup
        .iter()
        .any(|chat| { chat.get("id").and_then(Value::as_str) == Some(remote_chat_id.as_str()) }));
    cleanup.chat_id = None;
}

#[tokio::test]
async fn cleanup_confirms_absence_from_authenticated_chat_list_after_detail_401() {
    let (base_url, worker) = start_cleanup_verification_server();
    let client = OpenWebUiClient::new(
        &base_url,
        OpenWebUiAuth::ApiKey(SecretValue::new("fixture-key")),
    )
    .unwrap();
    let list_key = SecretValue::new("fixture-key");
    let result = delete_and_verify_chat(&client, &base_url, Some(&list_key), "probe-chat").await;
    let requests = worker.join().unwrap();

    assert!(
        result.is_ok(),
        "exact authenticated list should prove absence"
    );
    assert!(requests[0].starts_with("DELETE /api/v1/chats/probe-chat "));
    assert!(requests[1].starts_with("GET /api/v1/chats/probe-chat "));
    assert!(requests[2]
        .starts_with("GET /api/v1/chats/?page=1&include_folders=true&include_pinned=true "));
}

fn start_cleanup_verification_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let replies = [(200, "{}"), (401, "{}"), (200, "[]")];
        let mut requests = Vec::new();
        for (status, body) in replies {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let request = read_request_head(&mut stream);
            let response = format!(
                "HTTP/1.1 {status} Mock\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(request);
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn read_request_head(stream: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 1024];
    while !bytes.windows(4).any(|window| window == b"\r\n\r\n") {
        let count = stream.read(&mut chunk).unwrap();
        assert_ne!(count, 0, "client closed before sending request headers");
        bytes.extend_from_slice(&chunk[..count]);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Live Open WebUI tests call a real server and can incur inference cost, so they
/// run only when OWUI_LIVE_TESTS=1 is set explicitly.
fn live_tests_disabled() -> bool {
    if std::env::var("OWUI_LIVE_TESTS").as_deref() == Ok("1") {
        return false;
    }
    eprintln!(
        "skipped live Open WebUI test: set OWUI_LIVE_TESTS=1 to run it (incurs inference cost)"
    );
    true
}
