use conversation_model::{Conversation, SyncPolicy};
use owuichy_app_core::{AppCore, AppCoreError};
use owuichy_openwebui_protocol::{OpenWebUiAuth, OpenWebUiError};
use owuichy_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use owuichy_storage::SqliteRepository;
use std::io::{Read, Write};
use std::net::TcpListener;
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

fn temporary_app() -> (AppCore, TemporaryDatabase) {
    let path = std::env::temp_dir().join(format!("omarchy-delete-{}.sqlite3", Uuid::new_v4()));
    (AppCore::open(&path).unwrap(), TemporaryDatabase(path))
}

/// Answers exactly one request with `status` and returns the request line.
fn start_delete_server(status: u16) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut buffer = [0_u8; 4096];
        let read = stream.read(&mut buffer).unwrap();
        let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
        let body = "{}";
        let response = format!(
            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(response.as_bytes()).unwrap();
        request.lines().next().unwrap_or_default().to_owned()
    });
    (format!("http://{address}"), worker)
}

/// A synced, uploaded conversation bound to a freshly saved mock instance.
fn synced_conversation(
    app: &mut AppCore,
    database: &TemporaryDatabase,
    base_url: &str,
) -> (Conversation, CredentialCleanup) {
    let instance = app
        .save_openwebui_instance(
            "Mock Open WebUI",
            base_url,
            OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-api-key")),
        )
        .unwrap();
    let mut conversation = Conversation::new("Synced chat");
    conversation.sync_policy = SyncPolicy::Synced;
    conversation.sync_instance_id = Some(instance.id.to_string());
    conversation
        .remote_mappings
        .insert(instance.id.to_string(), "remote-chat-1".to_owned());
    let mut repository = SqliteRepository::open(&database.0).unwrap();
    repository.save_conversation(&conversation).unwrap();
    (conversation, CredentialCleanup(instance.credential_id))
}

#[tokio::test]
async fn deleting_a_local_only_conversation_removes_it_and_its_messages() {
    let (mut app, _database) = temporary_app();
    let conversation = app.create_conversation("Local chat").unwrap();

    app.delete_conversation(conversation.id).await.unwrap();

    assert!(app.load_conversation(conversation.id).unwrap().is_none());
    assert!(app
        .list_conversations(10)
        .unwrap()
        .iter()
        .all(|summary| summary.id != conversation.id));
}

#[tokio::test]
async fn deleting_a_temporary_conversation_forgets_the_in_memory_copy() {
    let (mut app, _database) = temporary_app();
    let conversation = app.create_conversation("Scratch").unwrap();
    app.set_conversation_sync_policy(conversation.id, SyncPolicy::Temporary, None)
        .unwrap();
    assert!(app.load_conversation(conversation.id).unwrap().is_some());

    app.delete_conversation(conversation.id).await.unwrap();

    assert!(app.load_conversation(conversation.id).unwrap().is_none());
}

#[tokio::test]
async fn deleting_an_unknown_conversation_reports_it_was_not_found() {
    let (mut app, _database) = temporary_app();
    let missing = conversation_model::ConversationId(Uuid::new_v4());

    let result = app.delete_conversation(missing).await;

    assert!(matches!(result, Err(AppCoreError::ConversationNotFound(id)) if id == missing));
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn deleting_a_synced_conversation_deletes_the_remote_chat_first() {
    let (base_url, server) = start_delete_server(200);
    let (mut app, database) = temporary_app();
    let (conversation, _credential) = synced_conversation(&mut app, &database, &base_url);

    app.delete_conversation(conversation.id).await.unwrap();

    assert_eq!(
        server.join().unwrap(),
        "DELETE /api/v1/chats/remote-chat-1 HTTP/1.1"
    );
    assert!(app.load_conversation(conversation.id).unwrap().is_none());
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn a_remote_chat_that_is_already_gone_still_lets_the_local_copy_go() {
    let (base_url, server) = start_delete_server(404);
    let (mut app, database) = temporary_app();
    let (conversation, _credential) = synced_conversation(&mut app, &database, &base_url);

    app.delete_conversation(conversation.id).await.unwrap();

    server.join().unwrap();
    assert!(app.load_conversation(conversation.id).unwrap().is_none());
}

#[tokio::test]
#[ignore = "requires an unlocked session Secret Service"]
async fn a_failed_remote_delete_keeps_the_local_conversation() {
    let (base_url, server) = start_delete_server(500);
    let (mut app, database) = temporary_app();
    let (conversation, _credential) = synced_conversation(&mut app, &database, &base_url);

    let result = app.delete_conversation(conversation.id).await;

    server.join().unwrap();
    assert!(matches!(
        result,
        Err(AppCoreError::OpenWebUi(OpenWebUiError::HttpStatus {
            status: 500,
            ..
        }))
    ));
    assert!(
        app.load_conversation(conversation.id).unwrap().is_some(),
        "a chat that is still on the server must not vanish locally"
    );
}
