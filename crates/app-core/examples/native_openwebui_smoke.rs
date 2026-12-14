//! Full-Qt end-to-end smoke against a stateful loopback Open WebUI mock.
//!
//! Launches the real native app on an isolated profile with one saved Open
//! WebUI instance, lets QML (`--smoke-openwebui-flow`) send a message from the
//! empty startup draft, rename the new conversation and find it again through
//! local search, then checks both the app's SQLite state and what the mock
//! server received. Requires an unlocked Secret Service (one synthetic
//! credential is stored and deleted); never touches a real account.
use conversation_model::{ContentBlock, GenerationRoute, GenerationState, MessageRole};
use owuichy_app_core::AppCore;
use owuichy_openwebui_protocol::OpenWebUiAuth;
use owuichy_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use owuichy_storage::SqliteRepository;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use uuid::Uuid;

const REMOTE_CHAT_ID: &str = "smoke-remote-chat";
const ANSWER: &str = "Smoke response";
const RENAMED: &str = "Smoke renamed";

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() {
    if let Err(error) = run() {
        eprintln!("Native Open WebUI smoke failed: {error}");
        std::process::exit(1);
    }
}

fn ensure(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(message.to_owned().into())
    }
}

fn run() -> Result<()> {
    let binary = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: native_openwebui_smoke <native-app-binary>")?;
    ensure(binary.is_file(), "native app binary not found")?;
    let profile = Profile::new()?;
    let mut server = MockServer::start()?;
    let database = profile.data.join("owuichy/client.sqlite3");

    let mut core = AppCore::open(&database)?;
    let mut instance = core.save_openwebui_instance(
        "Smoke Open WebUI",
        server.url(),
        OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-smoke-token")),
    )?;
    instance.model_ids = vec!["smoke-model".into()];
    SqliteRepository::open(&database)?.save_openwebui_instance(&instance)?;
    let _credential = CredentialCleanup(instance.credential_id);
    drop(core);

    let mut app = NativeApp::spawn(&binary, &profile)?;
    let status = app.wait(Duration::from_secs(45))?;
    ensure(
        status.success(),
        "the app did not finish the draft-send, rename and search flow",
    )?;

    // The rename is pushed by the background sync worker; give it a moment.
    let deadline = Instant::now() + Duration::from_secs(15);
    while server.chat().pointer("/chat/title").and_then(Value::as_str) != Some(RENAMED) {
        ensure(
            Instant::now() < deadline,
            "the rename never reached the Open WebUI server",
        )?;
        thread::sleep(Duration::from_millis(100));
    }

    let events = server.events();
    let creates = events
        .iter()
        .filter(|event| event.method == "POST" && event.path == "/api/v1/chats/new")
        .count();
    ensure(
        creates == 1,
        "the first send must create exactly one remote chat",
    )?;
    let completions = events
        .iter()
        .filter(|event| event.method == "POST" && event.path == "/api/chat/completions")
        .collect::<Vec<_>>();
    ensure(
        completions.len() == 1,
        "expected exactly one completion request",
    )?;
    ensure(
        completions[0].body["model"] == "smoke-model"
            && completions[0].body["chat_id"] == REMOTE_CHAT_ID
            && completions[0].body["stream"] == true,
        "the completion request must target the smoke model and the created chat",
    )?;
    let remote_content = server
        .chat()
        .pointer("/chat/history/messages")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|messages| messages.values())
        .find(|message| message["role"] == "assistant")
        .and_then(|message| message["content"].as_str().map(str::to_owned));
    ensure(
        remote_content.as_deref() == Some(ANSWER),
        "the remote chat must hold the streamed answer",
    )?;

    let core = AppCore::open(&database)?;
    let summaries = core.list_conversations(10)?;
    ensure(
        summaries.len() == 1,
        "exactly one conversation should exist (no empty draft rows)",
    )?;
    let conversation = core
        .load_conversation(summaries[0].id)?
        .ok_or("conversation missing")?;
    ensure(
        conversation.title == RENAMED,
        "the rename must persist locally",
    )?;
    ensure(
        conversation.sync_instance_id.as_deref() == Some(instance.id.to_string().as_str()),
        "a draft sent with a server configured must be Synced to that server",
    )?;
    ensure(
        conversation
            .remote_mappings
            .get(&instance.id.to_string())
            .map(String::as_str)
            == Some(REMOTE_CHAT_ID),
        "the conversation must map to the remote chat",
    )?;
    let assistant = conversation
        .messages
        .iter()
        .find(|message| message.role == MessageRole::Assistant)
        .ok_or("assistant message missing")?;
    ensure(
        assistant.content_blocks == vec![ContentBlock::Text(ANSWER.into())],
        "the assistant message must hold the streamed answer",
    )?;
    ensure(
        assistant.generation_state() == Some(GenerationState::Completed)
            && assistant.generation_route() == Some(GenerationRoute::OpenWebUi),
        "the generation must be recorded as a completed Open WebUI turn",
    )?;
    ensure(
        !core.search_conversations(ANSWER, 10)?.is_empty(),
        "local search must find the streamed answer",
    )?;
    server.stop();
    println!("Native Open WebUI smoke passed: draft send created one Synced chat, streamed and imported the answer, rename synced remotely, local search found it");
    Ok(())
}

struct Profile {
    root: PathBuf,
    config: PathBuf,
    data: PathBuf,
    runtime: PathBuf,
}
impl Profile {
    fn new() -> Result<Self> {
        let scratch = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or("TMPDIR must name an absolute scratch directory")?;
        let root = scratch.join(format!("native-openwebui-smoke-{}", Uuid::new_v4()));
        let profile = Self {
            config: root.join("config"),
            data: root.join("data"),
            runtime: root.join("runtime"),
            root,
        };
        for path in [
            &profile.config,
            &profile.data,
            &profile.data.join("owuichy"),
            &profile.runtime,
        ] {
            std::fs::create_dir_all(path)?;
        }
        std::fs::set_permissions(
            &profile.runtime,
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )?;
        Ok(profile)
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct CredentialCleanup(CredentialId);
impl Drop for CredentialCleanup {
    fn drop(&mut self) {
        let _ = KeyringSecretStore.delete(self.0);
    }
}

struct NativeApp(Child);
impl NativeApp {
    fn spawn(binary: &Path, p: &Profile) -> Result<Self> {
        Ok(Self(
            Command::new(binary)
                .arg("--smoke-openwebui-flow")
                .env("HOME", &p.root)
                .env("XDG_CONFIG_HOME", &p.config)
                .env("XDG_DATA_HOME", &p.data)
                .env("XDG_CACHE_HOME", p.root.join("cache"))
                .env("XDG_STATE_HOME", p.root.join("state"))
                .env("XDG_RUNTIME_DIR", &p.runtime)
                .env("QT_QPA_PLATFORM", "offscreen")
                .env("QT_QUICK_BACKEND", "software")
                .env("QT_STYLE_OVERRIDE", "Fusion")
                .env("OWUICHY_PRESENTATION", "native")
                .env("OWUICHY_TEST_DISABLE_IPC", "1")
                .env_remove("QT_QPA_PLATFORMTHEME")
                .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?,
        ))
    }
    fn wait(&mut self, timeout: Duration) -> Result<std::process::ExitStatus> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.0.try_wait()? {
                return Ok(status);
            }
            ensure(Instant::now() < deadline, "the native app timed out")?;
            thread::sleep(Duration::from_millis(50));
        }
    }
}
impl Drop for NativeApp {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

#[derive(Clone)]
struct Event {
    method: String,
    path: String,
    body: Value,
}

struct MockServer {
    url: String,
    stop: Arc<AtomicBool>,
    events: Arc<Mutex<Vec<Event>>>,
    chats: Arc<Mutex<BTreeMap<String, Value>>>,
    worker: Option<JoinHandle<()>>,
}
impl MockServer {
    fn start() -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let url = format!("http://{}", listener.local_addr()?);
        let stop = Arc::new(AtomicBool::new(false));
        let events = Arc::new(Mutex::new(Vec::new()));
        let chats = Arc::new(Mutex::new(BTreeMap::new()));
        let (s, e, c) = (stop.clone(), events.clone(), chats.clone());
        let worker = thread::spawn(move || {
            while !s.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        if let Some((method, path, body)) = read_request(&mut stream) {
                            let body = serde_json::from_str(&body).unwrap_or(Value::Null);
                            let (status, content_type, response) =
                                handle(&c, &method, &path, &body);
                            e.lock().unwrap().push(Event { method, path, body });
                            let head = format!(
                                "HTTP/1.1 {status} OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                response.len()
                            );
                            let _ = stream.write_all(head.as_bytes());
                            let _ = stream.write_all(response.as_bytes());
                        }
                    }
                    Err(_) => thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Ok(Self {
            url,
            stop,
            events,
            chats,
            worker: Some(worker),
        })
    }
    fn url(&self) -> &str {
        &self.url
    }
    fn events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }
    fn chat(&self) -> Value {
        self.chats
            .lock()
            .unwrap()
            .get(REMOTE_CHAT_ID)
            .cloned()
            .unwrap_or(Value::Null)
    }
    fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A just-enough Open WebUI: chat list/create/read/update plus a streamed
/// completion that, like the real server, writes the final answer into the
/// stored chat history.
fn handle(
    chats: &Mutex<BTreeMap<String, Value>>,
    method: &str,
    path: &str,
    body: &Value,
) -> (u16, &'static str, String) {
    let json = |status, value: Value| (status, "application/json", value.to_string());
    let mut chats = chats.lock().unwrap();
    let chat_path = format!("/api/v1/chats/{REMOTE_CHAT_ID}");
    match (method, path) {
        ("GET", p) if p.starts_with("/api/v1/chats/?") => json(
            200,
            Value::Array(chats.keys().map(|id| json!({"id": id})).collect()),
        ),
        ("POST", "/api/v1/chats/new") => {
            let chat = json!({"id": REMOTE_CHAT_ID, "chat": body["chat"].clone()});
            chats.insert(REMOTE_CHAT_ID.into(), chat.clone());
            json(200, chat)
        }
        ("GET", p) if p == chat_path => match chats.get(REMOTE_CHAT_ID) {
            Some(chat) => json(200, chat.clone()),
            None => json(404, json!({})),
        },
        ("POST", p) if p == chat_path => {
            chats.insert(
                REMOTE_CHAT_ID.into(),
                json!({"id": REMOTE_CHAT_ID, "chat": body["chat"].clone()}),
            );
            json(200, Value::Null)
        }
        ("GET", p) if p == format!("/api/v1/chats/{REMOTE_CHAT_ID}/runs") => {
            json(200, json!({"task_ids": []}))
        }
        ("POST", "/api/chat/completions") => {
            if let (Some(chat), Some(id)) = (chats.get_mut(REMOTE_CHAT_ID), body["id"].as_str()) {
                if let Some(message) = chat.pointer_mut(&format!("/chat/history/messages/{id}")) {
                    message["content"] = json!(ANSWER);
                    message["done"] = json!(true);
                }
            }
            (
                200,
                "text/event-stream",
                format!(
                    "data: {}\n\ndata: [DONE]\n\n",
                    json!({"choices":[{"delta":{"content":ANSWER}}]})
                ),
            )
        }
        _ => json(404, json!({})),
    }
}

fn read_request(stream: &mut TcpStream) -> Option<(String, String, String)> {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 4096];
    let mut total = None;
    loop {
        let count = stream.read(&mut chunk).ok()?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
        if total.is_none() {
            if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                let length = String::from_utf8_lossy(&bytes[..end])
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .find_map(|(name, value)| {
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or_default();
                total = Some(end + 4 + length);
            }
        }
        if total.is_some_and(|length| bytes.len() >= length) {
            break;
        }
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let header_end = text.find("\r\n\r\n")?;
    let mut line = text.lines().next()?.split_whitespace();
    Some((
        line.next()?.into(),
        line.next()?.into(),
        text[header_end + 4..].into(),
    ))
}
