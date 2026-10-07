use futures_util::StreamExt;
use omarchy_owui_app_core::AppCore;
use omarchy_owui_openwebui_protocol::OpenWebUiAuth;
use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::thread::{self, JoinHandle};
use std::time::Duration;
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

fn start_search_server() -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let mut requests = Vec::new();
        let mut uploaded_chat = Value::Null;
        for _ in 0..13 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let request = read_request(&mut stream);
            let path = request.lines().next().unwrap_or_default().to_owned();
            let (content_type, body) = if path.starts_with("GET /api/config ") {
                (
                    "application/json",
                    r#"{"version":"0.11.4","features":{"web_search":true}}"#.to_owned(),
                )
            } else if path.starts_with("GET /api/models ") {
                (
                    "application/json",
                    r#"{"data":[{"id":"search-model"}]}"#.to_owned(),
                )
            } else if path.starts_with("POST /api/v1/chats/new ") {
                let sent: Value =
                    serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
                uploaded_chat = sent["chat"].clone();
                let assistant_remote_id = uploaded_chat["history"]["currentId"].as_str().unwrap();
                assert_eq!(
                    uploaded_chat["history"]["messages"][assistant_remote_id]["done"],
                    false
                );
                assert_eq!(
                    uploaded_chat["history"]["messages"][assistant_remote_id]["modelIdx"],
                    0
                );
                (
                    "application/json",
                    r#"{"id":"remote-search-chat"}"#.to_owned(),
                )
            } else if path.starts_with("GET /api/v1/chats/remote-search-chat ") {
                (
                    "application/json",
                    json!({"id":"remote-search-chat","chat":uploaded_chat}).to_string(),
                )
            } else if path.starts_with("POST /api/v1/chats/remote-search-chat ") {
                let sent: Value =
                    serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
                uploaded_chat = sent["chat"].clone();
                ("application/json", r#"{"updated":true}"#.to_owned())
            } else if path.starts_with("POST /api/chat/completions ") {
                let completion: Value =
                    serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
                if completion["features"]["web_search"] == true {
                    let assistant_id = completion["id"].as_str().unwrap().to_owned();
                    let tool_output = json!({"results":[{"title":"Tool source","link":"https://example.test/tool","snippet":"Tool snippet"}]}).to_string();
                    uploaded_chat["history"]["messages"][&assistant_id]["content"] =
                        json!("Search result answer");
                    uploaded_chat["history"]["messages"][&assistant_id]["sources"] = json!([
                        {"title":"Search source","url":"https://example.test/source","snippet":"A source snippet"}
                    ]);
                    uploaded_chat["history"]["messages"][&assistant_id]["output"] = json!([
                        {"type":"function_call","name":"search_web","status":"completed","call_id":"call-search"},
                        {"type":"function_call_output","status":"completed","call_id":"call-search","output":[{"type":"text","text":tool_output}]}
                    ]);
                    (
                        "text/event-stream",
                        concat!(
                            "data: {\"choices\":[{\"delta\":{\"content\":\"Search result answer\"}}]}\n\n",
                            "data: [DONE]\n\n"
                        )
                        .to_owned(),
                    )
                } else {
                    assert_eq!(completion["features"]["web_search"], false);
                    let assistant_id = completion["id"].as_str().unwrap();
                    uploaded_chat["history"]["messages"][assistant_id]["content"] =
                        json!("Open WebUI ordinary answer");
                    uploaded_chat["history"]["messages"][assistant_id]["done"] = json!(true);
                    (
                        "text/event-stream",
                        concat!(
                            "data: {\"choices\":[{\"delta\":{\"content\":\"Open WebUI ordinary answer\"}}]}\n\n",
                            "data: [DONE]\n\n"
                        )
                        .to_owned(),
                    )
                }
            } else {
                panic!("unexpected mock request: {path}");
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
            requests.push(format!("{path}\n{request}"));
        }
        requests
    });
    (format!("http://{address}"), worker)
}

fn read_request(stream: &mut TcpStream) -> String {
    let mut bytes = Vec::new();
    loop {
        let mut chunk = [0; 2048];
        let length = stream.read(&mut chunk).unwrap();
        if length == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..length]);
        let Some(header_end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") else {
            continue;
        };
        let headers = String::from_utf8_lossy(&bytes[..header_end]);
        let body_length = headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().ok())
                    .flatten()
            })
            .unwrap_or(0);
        if bytes.len() >= header_end + 4 + body_length {
            break;
        }
    }
    String::from_utf8(bytes).unwrap()
}

#[tokio::test]
#[ignore = "requires an unlocked local Secret Service"]
async fn synced_turn_uploads_before_streaming_search_through_openwebui() {
    let path = std::env::temp_dir().join(format!("omarchy-search-{}.sqlite3", Uuid::new_v4()));
    let _database = TemporaryDatabase(path.clone());
    let (base_url, server) = start_search_server();
    let mut app = AppCore::open(&path).unwrap();
    let instance = app
        .save_openwebui_instance(
            "Search mock",
            base_url,
            OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-search-key")),
        )
        .unwrap();
    let _credential = CredentialCleanup(instance.credential_id);
    app.discover_openwebui_capabilities(instance.id)
        .await
        .unwrap();

    let conversation = app.create_conversation("Search route").unwrap();
    let mut conversation = app
        .set_conversation_sync_policy(
            conversation.id,
            conversation_model::SyncPolicy::Synced,
            Some(instance.id),
        )
        .unwrap();
    let user_id = app
        .append_message(
            &mut conversation,
            None,
            conversation_model::MessageRole::User,
            vec![conversation_model::ContentBlock::Text(
                "find recent news".into(),
            )],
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
    let mut stream = app
        .start_openwebui_search(
            instance.id,
            conversation.id,
            "search-model",
            remote_assistant_id,
            Uuid::new_v4(),
            vec![json!({"role":"user","content":"find recent news"})],
        )
        .await
        .unwrap();
    let mut conversation = app.load_conversation(conversation.id).unwrap().unwrap();
    let mut answer = String::new();
    while let Some(delta) = stream.next().await {
        answer.push_str(delta.unwrap().content.as_deref().unwrap_or_default());
        app.update_openwebui_assistant_content(
            &mut conversation,
            assistant_id,
            instance.id,
            answer.clone(),
        )
        .unwrap();
    }
    assert_eq!(answer, "Search result answer");
    assert_eq!(conversation.active_message_id, Some(assistant_id));
    app.complete_openwebui_assistant_placeholder(&mut conversation, assistant_id, instance.id)
        .unwrap();

    let saved = app.load_conversation(conversation.id).unwrap().unwrap();
    let saved_assistant = saved
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();
    assert_eq!(
        saved_assistant.remote_mappings[&instance.id.to_string()],
        remote_assistant_id.to_string()
    );
    assert!(!saved_assistant
        .metadata
        .contains_key("openwebui.incomplete"));
    assert_eq!(
        saved_assistant.content_blocks,
        vec![conversation_model::ContentBlock::Text(
            "Search result answer".to_owned()
        )]
    );

    let imported = app
        .import_openwebui_chat(instance.id, "remote-search-chat")
        .await
        .unwrap();
    let imported_assistant = imported
        .messages
        .iter()
        .find(|message| message.id == assistant_id)
        .unwrap();
    assert!(imported_assistant.content_blocks.iter().any(|block| {
        matches!(block, conversation_model::ContentBlock::Source(source) if source.url == "https://example.test/source")
    }));
    assert!(imported_assistant.content_blocks.iter().any(|block| {
        matches!(block, conversation_model::ContentBlock::Source(source) if source.url == "https://example.test/tool")
    }));
    assert_eq!(
        app.openwebui_sync_status(instance.id, imported.id)
            .unwrap()
            .unwrap()
            .state,
        omarchy_owui_storage::SyncQueueState::Completed
    );

    let mut ordinary_conversation = imported;
    let ordinary_text = "Explain the search result without searching again";
    let ordinary_parent = ordinary_conversation.active_message_id;
    let ordinary_user_id = app
        .append_message(
            &mut ordinary_conversation,
            ordinary_parent,
            conversation_model::MessageRole::User,
            vec![conversation_model::ContentBlock::Text(ordinary_text.into())],
            None,
            None,
        )
        .unwrap();
    let ordinary_remote_id = Uuid::new_v4();
    let ordinary_assistant_id = app
        .append_openwebui_assistant_placeholder(
            &mut ordinary_conversation,
            Some(ordinary_user_id),
            instance.id,
            ordinary_remote_id,
        )
        .unwrap();
    let mut ordinary_stream = app
        .start_openwebui_chat(
            instance.id,
            ordinary_conversation.id,
            "search-model",
            ordinary_remote_id,
            Uuid::new_v4(),
            vec![json!({"role":"user","content":ordinary_text})],
        )
        .await
        .unwrap();
    ordinary_conversation = app
        .load_conversation(ordinary_conversation.id)
        .unwrap()
        .unwrap();
    let mut ordinary_answer = String::new();
    while let Some(delta) = ordinary_stream.next().await {
        ordinary_answer.push_str(delta.unwrap().content.as_deref().unwrap_or_default());
        app.update_openwebui_assistant_content(
            &mut ordinary_conversation,
            ordinary_assistant_id,
            instance.id,
            ordinary_answer.clone(),
        )
        .unwrap();
    }
    app.complete_openwebui_assistant_placeholder(
        &mut ordinary_conversation,
        ordinary_assistant_id,
        instance.id,
    )
    .unwrap();
    let ordinary_imported = app
        .import_openwebui_chat(instance.id, "remote-search-chat")
        .await
        .unwrap();
    let ordinary_assistant = ordinary_imported
        .messages
        .iter()
        .find(|message| message.id == ordinary_assistant_id)
        .unwrap();
    assert_eq!(ordinary_answer, "Open WebUI ordinary answer");
    assert_eq!(
        ordinary_assistant.content_blocks,
        vec![conversation_model::ContentBlock::Text(ordinary_answer)]
    );

    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 13);
    assert!(requests[2].starts_with("POST /api/v1/chats/new "));
    assert!(requests[3].starts_with("GET /api/v1/chats/remote-search-chat "));
    let completion_requests = requests
        .iter()
        .filter(|request| request.starts_with("POST /api/chat/completions "))
        .collect::<Vec<_>>();
    assert_eq!(completion_requests.len(), 2);
    let completion: Value =
        serde_json::from_str(completion_requests[0].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(completion["features"]["web_search"], true);
    assert_eq!(completion["chat_id"], "remote-search-chat");
    assert_eq!(completion["model"], "search-model");
    assert_eq!(completion["messages"][0]["content"], "find recent news");
    let update_index = requests
        .iter()
        .position(|request| request.starts_with("POST /api/v1/chats/remote-search-chat "))
        .unwrap();
    assert!(requests[update_index - 1].starts_with("GET /api/v1/chats/remote-search-chat "));
    assert!(requests[update_index + 1].starts_with("GET /api/v1/chats/remote-search-chat "));
    let ordinary_completion: Value =
        serde_json::from_str(completion_requests[1].split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(ordinary_completion["features"]["web_search"], false);
    assert_eq!(ordinary_completion["chat_id"], "remote-search-chat");
    assert_eq!(ordinary_completion["model"], "search-model");
}
