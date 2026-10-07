use conversation_model::{ContentBlock, MessageRole, SyncPolicy};
use futures_util::StreamExt;
use omarchy_owui_app_core::AppCore;
use omarchy_owui_openwebui_protocol::{
    openwebui_chat_title, OpenWebUiAuth, OpenWebUiClient, OpenWebUiError,
};
use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use omarchy_owui_storage::SyncQueueState;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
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
    chat_id: Option<String>,
}

impl Drop for RemoteChatCleanup {
    fn drop(&mut self) {
        if let Some(chat_id) = self.chat_id.take() {
            let client = self.client.clone();
            let _ = std::thread::spawn(move || {
                if let Ok(runtime) = Builder::new_current_thread().enable_all().build() {
                    let _ = runtime.block_on(client.delete_chat(&chat_id));
                }
            })
            .join();
        }
    }
}

#[tokio::test]
#[ignore = "requires OWUI_API_KEY or OWUI_USER/OWUI_PW, live network, and unlocked Secret Service"]
async fn live_upload_reads_back_exact_chat_then_deletes_only_its_probe() {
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
        .set_conversation_sync_policy(local_id, SyncPolicy::Synced, Some(instance.id))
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
    assert_eq!(stored.sync_policy, SyncPolicy::Synced);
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

    client.delete_chat(&remote_chat_id).await.unwrap();
    match client.get_chat(&remote_chat_id).await {
        Err(OpenWebUiError::HttpStatus {
            status: 401 | 404, ..
        }) => cleanup.chat_id = None,
        Err(OpenWebUiError::HttpStatus { status, .. }) => {
            panic!("deleted disposable chat returned HTTP {status} on readback")
        }
        Err(error) => panic!("deleted disposable chat readback failed: {error}"),
        Ok(value) => panic!(
            "deleted disposable chat remained readable (empty={}, chat_missing={})",
            value.as_object().is_some_and(|object| object.is_empty()),
            value.get("chat").is_none_or(serde_json::Value::is_null)
        ),
    }
}
