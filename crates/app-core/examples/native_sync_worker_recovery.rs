use conversation_model::SyncPolicy;
use omarchy_owui_app_core::AppCore;
use omarchy_owui_openwebui_protocol::OpenWebUiAuth;
use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use omarchy_owui_storage::SyncQueueState;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const REMOTE_ID: &str = "native-worker-recovery-chat";
const INITIAL_CHAT: &str = r#"{"id":"native-worker-recovery-chat","chat":{"title":"Remote baseline","history":{"currentId":"remote-user","messages":{"remote-user":{"id":"remote-user","parentId":null,"childrenIds":[],"role":"user","content":"Keep this prompt","timestamp":1700000000}}}}}"#;
const LOCAL_TITLE: &str = "Local edit awaiting sync";
const LEASE_RECOVERY_TITLE: &str = "Local edit recovered after lease expiry";

fn main() {
    if let Err(error) = run() {
        eprintln!("Native Qt sync-worker recovery probe failed: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let binary = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: native_sync_worker_recovery <native-app-binary>")?;
    if !binary.is_file() {
        return Err(format!("native app binary not found: {}", binary.display()).into());
    }
    let profile = Profile::new()?;
    let mut server = MockServer::start()?;
    let database = profile.data.join("omarchy-owui/client.sqlite3");
    let mut core = AppCore::open(&database)?;
    let instance = core.save_openwebui_instance(
        "Native worker recovery probe",
        server.url(),
        OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-native-worker-token")),
    )?;
    let mut credential_cleanup = CredentialCleanup(Some(instance.credential_id));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let conversation = runtime.block_on(core.import_openwebui_chat(instance.id, REMOTE_ID))?;
    let conversation =
        core.set_conversation_sync_policy(conversation.id, SyncPolicy::Synced, Some(instance.id))?;
    core.rename_conversation(conversation.id, LOCAL_TITLE)?;
    let conversation_id = conversation.id;
    drop(runtime);
    drop(core);

    let mut first = NativeApp::spawn(&binary, &profile)?;
    let failed = server.wait_for_request(
        0,
        "POST",
        &format!("/api/v1/chats/{REMOTE_ID}"),
        &mut first,
        Duration::from_secs(20),
    )?;
    ensure(
        failed.planned_status == 503,
        "first update should observe the loopback outage",
    )?;
    wait_for_state(
        &database,
        instance.id,
        conversation_id,
        SyncQueueState::Pending,
        &mut first,
        Duration::from_secs(10),
    )?;
    first.kill()?;

    server.set_online(true);
    let mut restarted = NativeApp::spawn(&binary, &profile)?;
    wait_for_state(
        &database,
        instance.id,
        conversation_id,
        SyncQueueState::Completed,
        &mut restarted,
        Duration::from_secs(30),
    )?;
    restarted.kill()?;
    let lease_phase_start = server.event_count();

    let mut core = AppCore::open(&database)?;
    core.rename_conversation(conversation_id, LEASE_RECOVERY_TITLE)?;
    drop(core);
    server.hold_next_update();
    let mut leased = NativeApp::spawn(&binary, &profile)?;
    let held = server.wait_for_request(
        lease_phase_start,
        "POST",
        &format!("/api/v1/chats/{REMOTE_ID}"),
        &mut leased,
        Duration::from_secs(20),
    )?;
    ensure(
        held.planned_status == 503,
        "held update should be scheduled to fail without remote mutation",
    )?;
    wait_for_state(
        &database,
        instance.id,
        conversation_id,
        SyncQueueState::Processing,
        &mut leased,
        Duration::from_secs(10),
    )?;
    let core = AppCore::open(&database)?;
    let lease_until_ms = core
        .openwebui_sync_status(instance.id, conversation_id)?
        .ok_or("leased sync item disappeared")?
        .lease_until_ms
        .ok_or("processing sync item has no lease deadline")?;
    drop(core);
    leased.kill()?;
    wait_for_lease_expiry(
        &database,
        instance.id,
        conversation_id,
        lease_until_ms,
        Duration::from_secs(5),
    )?;
    server.release_held_update();
    let held_response = server.wait_for_response(held.sequence, Duration::from_secs(5))?;
    let response_attempted_at_ms = held_response
        .response_attempted_at_ms
        .ok_or("held response attempt was not recorded")?;
    ensure(
        response_attempted_at_ms >= lease_until_ms,
        "held mock response must not be attempted before lease expiry",
    )?;

    let mut lease_restarted = NativeApp::spawn(&binary, &profile)?;
    wait_for_state(
        &database,
        instance.id,
        conversation_id,
        SyncQueueState::Completed,
        &mut lease_restarted,
        Duration::from_secs(30),
    )?;
    lease_restarted.kill()?;
    server.stop()?;

    let updates = server
        .events()
        .into_iter()
        .filter(|event| {
            event.method == "POST" && event.path == format!("/api/v1/chats/{REMOTE_ID}")
        })
        .collect::<Vec<_>>();
    ensure(
        updates.len() == 4,
        "expected outage retry and active-lease recovery update pairs",
    )?;
    ensure(
        updates[0].planned_status == 503,
        "first update should fail during outage",
    )?;
    ensure(
        updates[1].planned_status == 200,
        "restarted worker should complete update",
    )?;
    ensure(
        updates[2].planned_status == 503 && updates[3].planned_status == 200,
        "expired active lease should be retried once and complete",
    )?;
    ensure(
        server
            .events()
            .iter()
            .all(|event| event.path != "/api/v1/chats/new"),
        "mapped retry must not create another chat",
    )?;
    let core = AppCore::open(&database)?;
    let recovered = core
        .load_conversation(conversation_id)?
        .ok_or("conversation disappeared")?;
    ensure(
        recovered.title == LEASE_RECOVERY_TITLE,
        "post-lease local edit must survive remote readback",
    )?;
    ensure(
        server
            .current_chat()
            .pointer("/chat/title")
            .and_then(Value::as_str)
            == Some(LEASE_RECOVERY_TITLE),
        "mock remote readback should contain the lease-recovered title",
    )?;
    ensure(
        core.openwebui_sync_status(instance.id, conversation_id)?
            .ok_or("sync item disappeared")?
            .state
            == SyncQueueState::Completed,
        "sync item should be completed",
    )?;
    drop(core);
    credential_cleanup.delete_now()?;
    println!("Native Qt sync worker recovery passed: pending retry and expired active-lease restart/readback");
    Ok(())
}

fn ensure(condition: bool, message: &'static str) -> Result<(), Box<dyn std::error::Error>> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}

fn epoch_millis() -> Result<i64, Box<dyn std::error::Error>> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}

fn epoch_millis_if_available() -> Option<i64> {
    epoch_millis().ok()
}

fn wait_for_state(
    database: &Path,
    instance: Uuid,
    conversation: conversation_model::ConversationId,
    expected: SyncQueueState,
    child: &mut NativeApp,
    timeout: Duration,
) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = Instant::now() + timeout;
    loop {
        let core = AppCore::open(database)?;
        let state = core
            .openwebui_sync_status(instance, conversation)?
            .ok_or("sync item disappeared")?
            .state;
        if state == expected {
            return Ok(());
        }
        if let Some(exit) = child.0.try_wait()? {
            return Err(format!("native app exited before {expected:?}: {exit}").into());
        }
        if Instant::now() >= deadline {
            return Err(format!("native worker stayed in {state:?}; expected {expected:?}").into());
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn wait_for_lease_expiry(
    database: &Path,
    instance: Uuid,
    conversation: conversation_model::ConversationId,
    lease_until_ms: i64,
    timeout: Duration,
) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = Instant::now() + timeout;
    loop {
        let core = AppCore::open(database)?;
        let status = core
            .openwebui_sync_status(instance, conversation)?
            .ok_or("sync item disappeared while waiting for lease expiry")?;
        ensure(
            status.state == SyncQueueState::Processing,
            "killed worker's queue item changed before lease expiry",
        )?;
        let now_ms = epoch_millis()?;
        if now_ms >= lease_until_ms {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("sync lease did not expire before the test deadline".into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

struct Profile {
    root: PathBuf,
    config: PathBuf,
    data: PathBuf,
    runtime: PathBuf,
}
impl Profile {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let scratch = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or("TMPDIR must name the configured task scratch directory")?;
        let root = scratch.join(format!("native-sync-worker-{}", Uuid::new_v4()));
        let profile = Self {
            config: root.join("config"),
            data: root.join("data"),
            runtime: root.join("runtime"),
            root,
        };
        for path in [
            &profile.config,
            &profile.data,
            &profile.data.join("omarchy-owui"),
            &profile.runtime,
        ] {
            std::fs::create_dir_all(path)?;
        }
        #[cfg(unix)]
        std::fs::set_permissions(
            &profile.runtime,
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )?;
        Ok(profile)
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        // Profile is created before the server and app children, so their Drop
        // guards stop/reap them before the isolated state directory is removed.
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct CredentialCleanup(Option<CredentialId>);
impl CredentialCleanup {
    fn delete_now(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(id) = self.0 {
            KeyringSecretStore.delete(id)?;
            self.0 = None;
        }
        Ok(())
    }
}
impl Drop for CredentialCleanup {
    fn drop(&mut self) {
        if let Some(id) = self.0 {
            let _ = KeyringSecretStore.delete(id);
        }
    }
}

struct NativeApp(Child);
impl NativeApp {
    fn spawn(binary: &Path, p: &Profile) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self(
            Command::new(binary)
                .env("HOME", &p.root)
                .env("XDG_CONFIG_HOME", &p.config)
                .env("XDG_DATA_HOME", &p.data)
                .env("XDG_CACHE_HOME", p.root.join("cache"))
                .env("XDG_STATE_HOME", p.root.join("state"))
                .env("XDG_RUNTIME_DIR", &p.runtime)
                .env("QT_QPA_PLATFORM", "offscreen")
                .env("QT_QUICK_BACKEND", "software")
                .env("QT_STYLE_OVERRIDE", "Fusion")
                .env("OMARCHY_OWUI_PRESENTATION", "native")
                .env("OMARCHY_OWUI_TEST_DISABLE_IPC", "1")
                .env("OMARCHY_OWUI_TEST_SYNC_LEASE_MS", "800")
                .env_remove("QT_QPA_PLATFORMTHEME")
                .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?,
        ))
    }
    fn kill(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if self.0.try_wait()?.is_none() {
            self.0.kill()?;
        }
        let _ = self.0.wait()?;
        Ok(())
    }
}
impl Drop for NativeApp {
    fn drop(&mut self) {
        let _ = self.kill();
    }
}

#[derive(Clone, Debug)]
struct Event {
    sequence: usize,
    method: String,
    path: String,
    planned_status: u16,
    response_attempted_at_ms: Option<i64>,
    response_written: Option<bool>,
}
struct MockServer {
    url: String,
    online: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    events: Arc<Mutex<Vec<Event>>>,
    current_chat: Arc<Mutex<Value>>,
    hold_next_update: Arc<AtomicBool>,
    release_held_update: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<Event, String>>,
    worker: Option<JoinHandle<()>>,
}
impl MockServer {
    fn start() -> Result<Self, Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let online = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        let events = Arc::new(Mutex::new(Vec::new()));
        let current_chat = Arc::new(Mutex::new(
            serde_json::from_str::<Value>(INITIAL_CHAT).unwrap(),
        ));
        let hold_next_update = Arc::new(AtomicBool::new(false));
        let release_held_update = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<Result<Event, String>>();
        let (is_online, stop, recorded, hold, release) = (
            online.clone(),
            stopped.clone(),
            events.clone(),
            hold_next_update.clone(),
            release_held_update.clone(),
        );
        let server_current_chat = Arc::clone(&current_chat);
        let worker = thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                let (mut stream, _) = match listener.accept() {
                    Ok(pair) => pair,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(error) => {
                        let _ = tx.send(Err(format!("mock accept failed: {error}")));
                        break;
                    }
                };
                if let Err(error) = stream.set_read_timeout(Some(Duration::from_secs(3))) {
                    let _ = tx.send(Err(format!("mock socket timeout setup failed: {error}")));
                    break;
                }
                let (method, path, body) = match read_request(&mut stream) {
                    Ok(request) => request,
                    Err(error) => {
                        let _ = tx.send(Err(format!("mock request read failed: {error}")));
                        break;
                    }
                };
                let (status, response, hold_response) = if method == "GET"
                    && path.starts_with("/api/v1/chats/?")
                {
                    (200, json!([{"id": REMOTE_ID}]).to_string(), false)
                } else if method == "GET" && path == format!("/api/v1/chats/{REMOTE_ID}") {
                    (200, server_current_chat.lock().unwrap().to_string(), false)
                } else if method == "POST" && path == format!("/api/v1/chats/{REMOTE_ID}") {
                    if hold.swap(false, Ordering::AcqRel) {
                        (503, "{}".to_owned(), true)
                    } else if is_online.load(Ordering::Acquire) {
                        let payload = match serde_json::from_str::<Value>(&body) {
                            Ok(payload) => payload,
                            Err(error) => {
                                let _ =
                                    tx.send(Err(format!("mock update JSON was invalid: {error}")));
                                break;
                            }
                        };
                        *server_current_chat.lock().unwrap() =
                            json!({"id": REMOTE_ID, "chat": payload["chat"].clone()});
                        (200, String::new(), false)
                    } else {
                        (503, "{}".to_owned(), false)
                    }
                } else {
                    (404, "{}".to_owned(), false)
                };
                let event = {
                    let mut recorded = recorded.lock().unwrap();
                    let event = Event {
                        sequence: recorded.len(),
                        method,
                        path,
                        planned_status: status,
                        response_attempted_at_ms: None,
                        response_written: None,
                    };
                    recorded.push(event.clone());
                    event
                };
                let _ = tx.send(Ok(event.clone()));
                if hold_response {
                    while !release.load(Ordering::Acquire) && !stop.load(Ordering::Acquire) {
                        thread::sleep(Duration::from_millis(5));
                    }
                }
                let response_written = respond(&mut stream, status, &response);
                if let Some(event) = recorded.lock().unwrap().get_mut(event.sequence) {
                    event.response_attempted_at_ms = epoch_millis_if_available();
                    event.response_written = Some(response_written);
                }
            }
        });
        Ok(Self {
            url: format!("http://{address}"),
            online,
            stopped,
            events,
            current_chat,
            hold_next_update,
            release_held_update,
            rx,
            worker: Some(worker),
        })
    }
    fn url(&self) -> String {
        self.url.clone()
    }
    fn set_online(&self, value: bool) {
        self.online.store(value, Ordering::Release);
    }
    fn hold_next_update(&self) {
        self.release_held_update.store(false, Ordering::Release);
        self.hold_next_update.store(true, Ordering::Release);
    }
    fn release_held_update(&self) {
        self.release_held_update.store(true, Ordering::Release);
    }
    fn events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }
    fn current_chat(&self) -> Value {
        self.current_chat.lock().unwrap().clone()
    }
    fn event_count(&self) -> usize {
        self.events.lock().unwrap().len()
    }
    fn wait_for_response(
        &self,
        sequence: usize,
        timeout: Duration,
    ) -> Result<Event, Box<dyn std::error::Error>> {
        let deadline = Instant::now() + timeout;
        loop {
            let event = self
                .events
                .lock()
                .unwrap()
                .get(sequence)
                .cloned()
                .ok_or("mock request event disappeared")?;
            if event.response_attempted_at_ms.is_some() && event.response_written.is_some() {
                return Ok(event);
            }
            if Instant::now() >= deadline {
                return Err("mock response attempt was not recorded before timeout".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
    fn wait_for_request(
        &self,
        after_sequence: usize,
        method: &str,
        path: &str,
        child: &mut NativeApp,
        timeout: Duration,
    ) -> Result<Event, Box<dyn std::error::Error>> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = child.0.try_wait()? {
                return Err(format!("native app exited early: {status}").into());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(format!("timed out waiting for {method} {path}").into());
            }
            match self
                .rx
                .recv_timeout(remaining.min(Duration::from_millis(50)))
            {
                Ok(Ok(event))
                    if event.sequence >= after_sequence
                        && event.method == method
                        && event.path == path =>
                {
                    return Ok(event)
                }
                Ok(Ok(_)) | Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Ok(Err(error)) => return Err(format!("mock server failed: {error}").into()),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("mock channel closed".into())
                }
            }
        }
    }
    fn stop(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        self.release_held_update.store(true, Ordering::Release);
        self.stopped.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.join().map_err(|_| "mock server panicked")?;
        }
        Ok(())
    }
}
impl Drop for MockServer {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn read_request(stream: &mut TcpStream) -> Result<(String, String, String), String> {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 2048];
    let mut total = None;
    loop {
        let count = stream.read(&mut chunk).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
        if total.is_none() {
            if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&bytes[..end]);
                let body_len = headers
                    .lines()
                    .filter_map(|l| l.split_once(':'))
                    .find_map(|(n, v)| {
                        n.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or_default();
                total = Some(end + 4 + body_len);
            }
        }
        if total.is_some_and(|length| bytes.len() >= length) {
            break;
        }
    }
    let text = String::from_utf8_lossy(&bytes);
    let header_end = text
        .find("\r\n\r\n")
        .ok_or_else(|| "request ended before headers were complete".to_owned())?;
    let mut line = text.lines().next().unwrap_or_default().split_whitespace();
    let method = line
        .next()
        .ok_or_else(|| "request method missing".to_owned())?;
    let path = line
        .next()
        .ok_or_else(|| "request path missing".to_owned())?;
    Ok((
        method.into(),
        path.into(),
        text.get(header_end.saturating_add(4)..)
            .unwrap_or_default()
            .into(),
    ))
}
fn respond(stream: &mut TcpStream, status: u16, body: &str) -> bool {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let response = format!("HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    stream.write_all(response.as_bytes()).is_ok()
}
