use conversation_model::{ContentBlock, MessageRole};
use owuichy_app_core::AppCore;
use owuichy_openwebui_protocol::{
    openwebui_chat_title, OpenWebUiAuth, OpenWebUiClient, OpenWebUiError,
};
use owuichy_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use owuichy_storage::{SqliteRepository, SyncQueueState};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use uuid::Uuid;

const DEFAULT_BASE_URL: &str = "https://chat.mmb2.click";
const DEFAULT_MODEL: &str = "nemotron-3-nano:30b";
const MAX_PROXY_HEADER_BYTES: usize = 16 * 1024;
const MAX_PROXY_BODY_BYTES: usize = 1_000_000;

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
        let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
    }
}

struct CredentialCleanup(CredentialId);

impl Drop for CredentialCleanup {
    fn drop(&mut self) {
        let _ = KeyringSecretStore.delete(self.0);
    }
}

struct CapturedRemoteChatCleanup {
    client: Arc<OpenWebUiClient>,
    base_url: String,
    list_api_key: Arc<SecretValue>,
    title: String,
    remote_id: Arc<Mutex<Option<String>>>,
    armed: bool,
}

impl CapturedRemoteChatCleanup {
    fn new(
        client: Arc<OpenWebUiClient>,
        base_url: String,
        list_api_key: Arc<SecretValue>,
        title: String,
        remote_id: Arc<Mutex<Option<String>>>,
    ) -> Self {
        Self {
            client,
            base_url,
            list_api_key,
            title,
            remote_id,
            armed: true,
        }
    }

    async fn cleanup_now(&mut self) -> Result<(), &'static str> {
        cleanup_remote_chat(
            &self.client,
            &self.base_url,
            &self.list_api_key,
            &self.title,
            &self.remote_id,
        )
        .await?;
        self.armed = false;
        Ok(())
    }
}

impl Drop for CapturedRemoteChatCleanup {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let client = self.client.clone();
        let base_url = self.base_url.clone();
        let list_api_key = self.list_api_key.clone();
        let title = self.title.clone();
        let remote_id = self.remote_id.clone();
        let _ = thread::spawn(move || {
            if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                if runtime
                    .block_on(cleanup_remote_chat(
                        &client,
                        &base_url,
                        &list_api_key,
                        &title,
                        &remote_id,
                    ))
                    .is_err()
                {
                    eprintln!(
                        "cleanup could not verify the disposable remote-create probe is absent"
                    );
                }
            }
        })
        .join();
    }
}

async fn cleanup_remote_chat(
    client: &OpenWebUiClient,
    base_url: &str,
    list_api_key: &SecretValue,
    title: &str,
    remote_id: &Arc<Mutex<Option<String>>>,
) -> Result<(), &'static str> {
    let captured_id = remote_id
        .lock()
        .map_err(|_| "remote ID state was unavailable")?
        .clone();
    let id = match captured_id {
        Some(id) => id,
        None => {
            let chats = client
                .list_chats()
                .await
                .map_err(|_| "could not identify a disposable chat for cleanup")?;
            let matches = chats
                .iter()
                .filter(|chat| openwebui_chat_title(chat) == Some(title))
                .filter_map(|chat| chat.get("id").and_then(Value::as_str))
                .map(str::to_owned)
                .collect::<Vec<_>>();
            match matches.as_slice() {
                [] => return Ok(()),
                [id] => id.clone(),
                _ => return Err("multiple chats matched the unique disposable title"),
            }
        }
    };

    match client.delete_chat(&id).await {
        Ok(())
        | Err(OpenWebUiError::HttpStatus {
            status: 404 | 410, ..
        }) => {}
        Err(_) => return Err("DELETE did not succeed or report absence"),
    }
    match client.get_chat_if_exists(&id).await {
        Ok(None) => {}
        Err(OpenWebUiError::HttpStatus { status: 401, .. }) => {
            verify_remote_chat_absent_from_list(base_url, list_api_key, &id).await?;
        }
        Ok(Some(_)) => return Err("exact chat lookup still succeeds after cleanup"),
        Err(_) => return Err("exact chat lookup did not prove absence"),
    }
    *remote_id
        .lock()
        .map_err(|_| "remote ID state was unavailable")? = None;
    Ok(())
}

async fn verify_remote_chat_absent_from_list(
    base_url: &str,
    api_key: &SecretValue,
    chat_id: &str,
) -> Result<(), &'static str> {
    let client = OpenWebUiClient::new(
        base_url,
        OpenWebUiAuth::ApiKey(SecretValue::new(api_key.expose_secret())),
    )
    .map_err(|_| "could not create a client for cleanup verification")?;
    let chats = client
        .list_chats()
        .await
        .map_err(|_| "authenticated chat-list cleanup verification failed")?;
    if chats
        .iter()
        .any(|chat| chat.get("id").and_then(Value::as_str) == Some(chat_id))
    {
        return Err("exact disposable chat remains in the authenticated list");
    }
    Ok(())
}

struct ParsedRequest {
    method: String,
    path: String,
    authorization: Option<String>,
    content_type: Option<String>,
    body: Vec<u8>,
}

#[derive(Clone, Copy)]
enum ProxyMode {
    DropCreateResponse,
    InjectMappedUpdate503,
    InjectMappedUpdateDisconnect,
}

struct ResponseDroppingProxy {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    create_attempts: Arc<AtomicUsize>,
    update_attempts: Arc<AtomicUsize>,
    injected_update_503: Arc<AtomicBool>,
    injected_update_disconnect: Arc<AtomicBool>,
    forwarded_updates: Arc<AtomicUsize>,
    rejected_update_posts: Arc<AtomicUsize>,
    dropped_success: Arc<AtomicBool>,
    rejected_unexpected: Arc<AtomicUsize>,
    worker_error: Arc<Mutex<Option<&'static str>>>,
    worker: Option<JoinHandle<()>>,
}

impl ResponseDroppingProxy {
    fn start(
        mode: ProxyMode,
        upstream_base_url: String,
        expected_title: String,
        expected_update_title: Option<String>,
        remote_id: Arc<Mutex<Option<String>>>,
    ) -> Result<Self, &'static str> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|_| "could not bind the isolated loopback proxy")?;
        let address = listener
            .local_addr()
            .map_err(|_| "could not inspect the loopback proxy address")?;
        let stop = Arc::new(AtomicBool::new(false));
        let create_attempts = Arc::new(AtomicUsize::new(0));
        let update_attempts = Arc::new(AtomicUsize::new(0));
        let injected_update_503 = Arc::new(AtomicBool::new(false));
        let injected_update_disconnect = Arc::new(AtomicBool::new(false));
        let forwarded_updates = Arc::new(AtomicUsize::new(0));
        let rejected_update_posts = Arc::new(AtomicUsize::new(0));
        let dropped_success = Arc::new(AtomicBool::new(false));
        let rejected_unexpected = Arc::new(AtomicUsize::new(0));
        let worker_error = Arc::new(Mutex::new(None));

        let thread_stop = stop.clone();
        let thread_attempts = create_attempts.clone();
        let thread_update_attempts = update_attempts.clone();
        let thread_injected_update_503 = injected_update_503.clone();
        let thread_injected_update_disconnect = injected_update_disconnect.clone();
        let thread_forwarded_updates = forwarded_updates.clone();
        let thread_rejected_update_posts = rejected_update_posts.clone();
        let thread_dropped = dropped_success.clone();
        let thread_rejected = rejected_unexpected.clone();
        let thread_error = worker_error.clone();
        let worker = thread::spawn(move || {
            let upstream_base = match reqwest::Url::parse(&upstream_base_url) {
                Ok(url) => url,
                Err(_) => {
                    set_worker_error(&thread_error, "upstream base URL was invalid");
                    return;
                }
            };
            let client = match reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(30))
                .build()
            {
                Ok(client) => client,
                Err(_) => {
                    set_worker_error(&thread_error, "upstream HTTP client could not be built");
                    return;
                }
            };

            while !thread_stop.load(Ordering::SeqCst) {
                let (mut stream, _) = match listener.accept() {
                    Ok(connection) => connection,
                    Err(_) if thread_stop.load(Ordering::SeqCst) => break,
                    Err(_) => {
                        set_worker_error(&thread_error, "loopback proxy accept failed");
                        break;
                    }
                };
                if thread_stop.load(Ordering::SeqCst) {
                    break;
                }
                if stream
                    .set_read_timeout(Some(Duration::from_secs(30)))
                    .is_err()
                {
                    set_worker_error(&thread_error, "loopback proxy timeout could not be set");
                    let _ = write_response(&mut stream, 500, b"proxy setup failed");
                    continue;
                }
                let request = match read_request(&mut stream) {
                    Ok(request) => request,
                    Err(_) => {
                        thread_rejected.fetch_add(1, Ordering::SeqCst);
                        let _ = write_response(&mut stream, 400, b"invalid proxy request");
                        continue;
                    }
                };
                if request.method == "POST" && request.path == "/api/v1/chats/new" {
                    let payload = match serde_json::from_slice::<Value>(&request.body) {
                        Ok(payload) => payload,
                        Err(_) => {
                            thread_rejected.fetch_add(1, Ordering::SeqCst);
                            let _ = write_response(&mut stream, 400, b"invalid create payload");
                            continue;
                        }
                    };
                    if openwebui_chat_title(&payload) != Some(expected_title.as_str()) {
                        thread_rejected.fetch_add(1, Ordering::SeqCst);
                        let _ = write_response(&mut stream, 403, b"create title not allowed");
                        continue;
                    }
                    if thread_attempts.fetch_add(1, Ordering::SeqCst) > 0 {
                        let _ = write_response(
                            &mut stream,
                            409,
                            b"duplicate create blocked by test proxy",
                        );
                        continue;
                    }
                    let (status, body) = match forward_request(&client, &upstream_base, request) {
                        Ok(response) => response,
                        Err(error) => {
                            set_worker_error(&thread_error, error);
                            let _ = write_response(&mut stream, 502, b"upstream create failed");
                            continue;
                        }
                    };
                    if (200..300).contains(&status) {
                        let created_id = serde_json::from_slice::<Value>(&body)
                            .ok()
                            .and_then(|response| {
                                response
                                    .get("id")
                                    .and_then(Value::as_str)
                                    .map(str::to_owned)
                            })
                            .filter(|id| !id.is_empty());
                        if let Some(created_id) = created_id {
                            if let Ok(mut stored_id) = remote_id.lock() {
                                *stored_id = Some(created_id);
                                if matches!(mode, ProxyMode::DropCreateResponse) {
                                    thread_dropped.store(true, Ordering::SeqCst);
                                    let _ = write_response(
                                        &mut stream,
                                        502,
                                        b"successful create response intentionally dropped",
                                    );
                                } else {
                                    let _ = write_response(&mut stream, status, &body);
                                }
                                continue;
                            }
                            set_worker_error(
                                &thread_error,
                                "remote create ID state was unavailable",
                            );
                        }
                    }
                    let _ = write_response(&mut stream, status, &body);
                    continue;
                }

                if matches!(
                    mode,
                    ProxyMode::InjectMappedUpdate503 | ProxyMode::InjectMappedUpdateDisconnect
                ) {
                    let target_id = remote_id.lock().ok().and_then(|id| id.clone());
                    let Some(target_id) = target_id else {
                        if request.method == "POST" {
                            thread_rejected_update_posts.fetch_add(1, Ordering::SeqCst);
                        }
                        thread_rejected.fetch_add(1, Ordering::SeqCst);
                        let _ = write_response(&mut stream, 403, b"mapped chat ID unavailable");
                        continue;
                    };
                    let target_path = format!("/api/v1/chats/{target_id}");
                    if request.path == target_path && request.method == "GET" {
                        match forward_request(&client, &upstream_base, request) {
                            Ok((status, body)) => {
                                let _ = write_response(&mut stream, status, &body);
                            }
                            Err(error) => {
                                set_worker_error(&thread_error, error);
                                let _ = write_response(&mut stream, 502, b"upstream read failed");
                            }
                        }
                        continue;
                    }
                    if request.path == target_path && request.method == "POST" {
                        let payload = match serde_json::from_slice::<Value>(&request.body) {
                            Ok(payload) => payload,
                            Err(_) => {
                                thread_rejected_update_posts.fetch_add(1, Ordering::SeqCst);
                                thread_rejected.fetch_add(1, Ordering::SeqCst);
                                let _ = write_response(&mut stream, 400, b"invalid update payload");
                                continue;
                            }
                        };
                        if expected_update_title.as_deref() != openwebui_chat_title(&payload) {
                            thread_rejected_update_posts.fetch_add(1, Ordering::SeqCst);
                            thread_rejected.fetch_add(1, Ordering::SeqCst);
                            let _ = write_response(&mut stream, 403, b"update title not allowed");
                            continue;
                        }
                        let attempt = thread_update_attempts.fetch_add(1, Ordering::SeqCst);
                        if attempt == 0 {
                            match mode {
                                ProxyMode::InjectMappedUpdate503 => {
                                    thread_injected_update_503.store(true, Ordering::SeqCst);
                                    let _ = write_response(
                                        &mut stream,
                                        503,
                                        b"transient update outage injected by test proxy",
                                    );
                                }
                                ProxyMode::InjectMappedUpdateDisconnect => {
                                    thread_injected_update_disconnect.store(true, Ordering::SeqCst);
                                    let _ = stream.shutdown(Shutdown::Both);
                                }
                                ProxyMode::DropCreateResponse => unreachable!(),
                            }
                            continue;
                        }
                        if attempt > 1 {
                            thread_rejected_update_posts.fetch_add(1, Ordering::SeqCst);
                            let _ = write_response(
                                &mut stream,
                                409,
                                b"extra mapped update blocked by test proxy",
                            );
                            continue;
                        }
                        thread_forwarded_updates.fetch_add(1, Ordering::SeqCst);
                        match forward_request(&client, &upstream_base, request) {
                            Ok((status, body)) => {
                                let _ = write_response(&mut stream, status, &body);
                            }
                            Err(error) => {
                                set_worker_error(&thread_error, error);
                                let _ = write_response(&mut stream, 502, b"upstream update failed");
                            }
                        }
                        continue;
                    }
                }

                if matches!(
                    mode,
                    ProxyMode::InjectMappedUpdate503 | ProxyMode::InjectMappedUpdateDisconnect
                ) && request.method == "POST"
                {
                    thread_rejected_update_posts.fetch_add(1, Ordering::SeqCst);
                }
                thread_rejected.fetch_add(1, Ordering::SeqCst);
                let _ = write_response(&mut stream, 403, b"proxy route not allowed");
            }
        });

        Ok(Self {
            address,
            stop,
            create_attempts,
            update_attempts,
            injected_update_503,
            injected_update_disconnect,
            forwarded_updates,
            rejected_update_posts,
            dropped_success,
            rejected_unexpected,
            worker_error,
            worker: Some(worker),
        })
    }

    fn base_url(&self) -> String {
        format!("http://{}/", self.address)
    }

    fn create_attempts(&self) -> usize {
        self.create_attempts.load(Ordering::SeqCst)
    }

    fn update_attempts(&self) -> usize {
        self.update_attempts.load(Ordering::SeqCst)
    }

    fn injected_update_503(&self) -> bool {
        self.injected_update_503.load(Ordering::SeqCst)
    }

    fn injected_update_disconnect(&self) -> bool {
        self.injected_update_disconnect.load(Ordering::SeqCst)
    }

    fn forwarded_updates(&self) -> usize {
        self.forwarded_updates.load(Ordering::SeqCst)
    }

    fn rejected_update_posts(&self) -> usize {
        self.rejected_update_posts.load(Ordering::SeqCst)
    }

    fn dropped_success(&self) -> bool {
        self.dropped_success.load(Ordering::SeqCst)
    }

    fn rejected_unexpected(&self) -> usize {
        self.rejected_unexpected.load(Ordering::SeqCst)
    }

    fn worker_error(&self) -> Option<&'static str> {
        self.worker_error.lock().ok().and_then(|error| *error)
    }
}

impl Drop for ResponseDroppingProxy {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.address);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn set_worker_error(state: &Mutex<Option<&'static str>>, error: &'static str) {
    if let Ok(mut state) = state.lock() {
        if state.is_none() {
            *state = Some(error);
        }
    }
}

fn forward_request(
    client: &reqwest::blocking::Client,
    upstream_base: &reqwest::Url,
    request: ParsedRequest,
) -> Result<(u16, Vec<u8>), &'static str> {
    let authorization = request
        .authorization
        .ok_or("authorization was missing from an allowed proxy request")?;
    let upstream_url = upstream_base
        .join(&request.path)
        .map_err(|_| "upstream URL could not be built")?;
    let method = reqwest::Method::from_bytes(request.method.as_bytes())
        .map_err(|_| "upstream method was invalid")?;
    let mut upstream_request = client
        .request(method, upstream_url)
        .header("authorization", authorization);
    if let Some(content_type) = request.content_type {
        upstream_request = upstream_request.header("content-type", content_type);
    }
    if !request.body.is_empty() {
        upstream_request = upstream_request.body(request.body);
    }
    let response = upstream_request
        .send()
        .map_err(|_| "upstream request failed")?;
    let status = response.status().as_u16();
    let body = response
        .bytes()
        .map_err(|_| "upstream response was unreadable")?
        .to_vec();
    Ok((status, body))
}

fn read_request(stream: &mut TcpStream) -> Result<ParsedRequest, &'static str> {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 4096];
    let (header_end, content_length) = loop {
        if let Some(header_end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            if header_end + 4 > MAX_PROXY_HEADER_BYTES {
                return Err("request headers exceeded proxy limit");
            }
            let header = std::str::from_utf8(&bytes[..header_end])
                .map_err(|_| "request headers were not UTF-8")?;
            let mut lines = header.split("\r\n");
            let request_line = lines.next().ok_or("request line was missing")?;
            let mut request_parts = request_line.split_whitespace();
            let method = request_parts.next();
            let path = request_parts.next();
            let version = request_parts.next();
            if method.is_none()
                || path.is_none_or(|path| !path.starts_with('/'))
                || !matches!(version, Some("HTTP/1.0" | "HTTP/1.1"))
                || request_parts.next().is_some()
            {
                return Err("request line was malformed");
            }
            let mut content_length = None;
            for line in lines {
                let (name, value) = line
                    .split_once(':')
                    .ok_or("request header line was malformed")?;
                if name.is_empty() || name.bytes().any(|byte| byte.is_ascii_whitespace()) {
                    return Err("request header name was malformed");
                }
                if name.eq_ignore_ascii_case("transfer-encoding") {
                    return Err("transfer encoding is not supported");
                }
                if name.eq_ignore_ascii_case("content-length") {
                    if content_length.is_some() {
                        return Err("duplicate content length");
                    }
                    content_length = Some(
                        value
                            .trim()
                            .parse::<usize>()
                            .map_err(|_| "content length was malformed")?,
                    );
                }
            }
            let content_length = content_length.unwrap_or(0);
            if content_length > MAX_PROXY_BODY_BYTES {
                return Err("request body exceeded the proxy bound");
            }
            if bytes.len() >= header_end + 4 + content_length {
                break (header_end, content_length);
            }
        } else if bytes.len() > MAX_PROXY_HEADER_BYTES {
            return Err("request headers exceeded proxy limit");
        }
        let count = stream.read(&mut chunk).map_err(|_| "request read failed")?;
        if count == 0 {
            return Err("client closed before sending the request");
        }
        bytes.extend_from_slice(&chunk[..count]);
    };

    let header =
        std::str::from_utf8(&bytes[..header_end]).map_err(|_| "request headers were not UTF-8")?;
    let mut lines = header.split("\r\n");
    let mut request_line = lines
        .next()
        .ok_or("request line was missing")?
        .split_whitespace();
    let method = request_line
        .next()
        .ok_or("request method was missing")?
        .to_owned();
    let path = request_line
        .next()
        .ok_or("request path was missing")?
        .to_owned();
    let mut authorization = None;
    let mut content_type = None;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("authorization") {
                authorization = Some(value.trim().to_owned());
            } else if name.eq_ignore_ascii_case("content-type") {
                content_type = Some(value.trim().to_owned());
            }
        }
    }
    let body_start = header_end + 4;
    let body_end = body_start + content_length;
    Ok(ParsedRequest {
        method,
        path,
        authorization,
        content_type,
        body: bytes[body_start..body_end].to_vec(),
    })
}

fn parse_request_bytes(request: &[u8]) -> Result<ParsedRequest, &'static str> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let mut client = TcpStream::connect(address).unwrap();
    let (mut server, _) = listener.accept().unwrap();
    client.write_all(request).unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();
    read_request(&mut server)
}

#[test]
fn request_parser_rejects_headers_over_its_bound() {
    let mut request = b"POST /api/v1/chats/new HTTP/1.1\r\nX-Fill: ".to_vec();
    request.extend(std::iter::repeat_n(b'x', 16 * 1024));
    request.extend_from_slice(b"\r\nContent-Length: 0\r\n\r\n");

    assert_eq!(
        parse_request_bytes(&request).err(),
        Some("request headers exceeded proxy limit")
    );
}

#[test]
fn request_parser_rejects_duplicate_content_lengths() {
    let request =
        b"POST /api/v1/chats/new HTTP/1.1\r\nContent-Length: 0\r\nContent-Length: 0\r\n\r\n";

    assert_eq!(
        parse_request_bytes(request).err(),
        Some("duplicate content length")
    );
}

#[test]
fn request_parser_rejects_malformed_request_lines() {
    let request = b"POST /api/v1/chats/new extra HTTP/1.1\r\nContent-Length: 0\r\n\r\n";

    assert_eq!(
        parse_request_bytes(request).err(),
        Some("request line was malformed")
    );
}

#[test]
fn mapped_update_proxy_counts_rejected_nonallowlisted_post_routes() {
    let remote_id = Arc::new(Mutex::new(Some("allowed-chat".to_owned())));
    let proxy = ResponseDroppingProxy::start(
        ProxyMode::InjectMappedUpdate503,
        "https://127.0.0.1:1/".to_owned(),
        "initial title".to_owned(),
        Some("updated title".to_owned()),
        remote_id,
    )
    .expect("start isolated mapped-update proxy");
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap();
    let response = client
        .post(format!("{}api/v1/chats/other-chat", proxy.base_url()))
        .bearer_auth("synthetic-proxy-test-token")
        .json(&serde_json::json!({"chat": {"title": "updated title"}}))
        .send()
        .expect("loopback proxy should reject the unallowlisted update");

    assert_eq!(response.status().as_u16(), 403);
    assert_eq!(proxy.rejected_update_posts(), 1);
    assert_eq!(proxy.update_attempts(), 0);
    assert_eq!(proxy.forwarded_updates(), 0);
    assert_eq!(proxy.worker_error(), None);
}

fn write_response(stream: &mut TcpStream, status: u16, body: &[u8]) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        409 => "Conflict",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        502 => "Bad Gateway",
        _ => "Upstream Response",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}

#[tokio::test]
#[ignore = "requires OWUI_API_KEY, live network, and unlocked Secret Service; creates and deletes one disposable chat"]
async fn live_create_response_loss_conflicts_after_server_acceptance_without_retry() {
    if live_tests_disabled() {
        return;
    }
    let api_key = std::env::var("OWUI_API_KEY").expect("OWUI_API_KEY is required");
    let upstream_base_url =
        std::env::var("OWUI_BASE_URL").unwrap_or_else(|_| DEFAULT_BASE_URL.to_owned());
    let model = std::env::var("MODEL_TO_USE").unwrap_or_else(|_| DEFAULT_MODEL.to_owned());
    let title = format!("Disposable create response-loss probe {}", Uuid::new_v4());
    let remote_client = Arc::new(
        OpenWebUiClient::new(
            &upstream_base_url,
            OpenWebUiAuth::ApiKey(SecretValue::new(api_key.clone())),
        )
        .expect("valid live OpenWebUI base URL"),
    );
    let remote_id = Arc::new(Mutex::new(None));
    let mut cleanup = CapturedRemoteChatCleanup::new(
        remote_client.clone(),
        upstream_base_url.clone(),
        Arc::new(SecretValue::new(api_key.clone())),
        title.clone(),
        remote_id.clone(),
    );
    let proxy = ResponseDroppingProxy::start(
        ProxyMode::DropCreateResponse,
        upstream_base_url.clone(),
        title.clone(),
        None,
        remote_id.clone(),
    )
    .expect("start bounded response-dropping proxy");

    let database_path = std::env::temp_dir().join(format!(
        "omarchy-live-create-loss-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _database_cleanup = TemporaryDatabase(database_path.clone());
    let mut app = AppCore::open(&database_path).expect("open isolated live-test database");
    let instance = app
        .save_openwebui_instance(
            "Live create response-loss probe",
            proxy.base_url(),
            OpenWebUiAuth::ApiKey(SecretValue::new(api_key)),
        )
        .expect("save disposable test instance");
    let _credential_cleanup = CredentialCleanup(instance.credential_id);
    let mut conversation = app
        .create_conversation(title.clone())
        .expect("create isolated conversation");
    let user_message_id = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![ContentBlock::Text(
                "Disposable remote-create response-loss probe; safe to delete.".into(),
            )],
            None,
            None,
        )
        .expect("append synthetic user message");
    app.append_message(
        &mut conversation,
        Some(user_message_id),
        MessageRole::Assistant,
        vec![ContentBlock::Text(
            "Static probe response; no model generation.".into(),
        )],
        Some(model.clone()),
        Some(model),
    )
    .expect("append synthetic assistant message");
    let conversation_id = conversation.id;
    app.attach_conversation_to_instance(conversation_id, instance.id)
        .expect("enable sync for the disposable conversation");
    let queued = app
        .enqueue_openwebui_sync(instance.id, conversation_id)
        .expect("enqueue the single disposable conversation");
    let first_result = app.process_next_openwebui_sync(instance.id, 30_000).await;
    let first_item = first_result
        .expect("process the one live create attempt")
        .expect("the disposable sync item should be claimed");

    assert!(
        proxy.dropped_success(),
        "proxy did not drop a successful create response"
    );
    assert_eq!(
        proxy.create_attempts(),
        1,
        "unexpected create attempt count"
    );
    assert_eq!(
        proxy.rejected_unexpected(),
        0,
        "proxy rejected an unexpected request"
    );
    assert_eq!(proxy.worker_error(), None, "response-dropping proxy failed");
    assert_eq!(first_item.id, queued.id);
    assert_eq!(first_item.state, SyncQueueState::Conflict);
    assert!(first_item
        .last_error
        .as_deref()
        .is_some_and(|error| error.contains("unknown")));

    let remote_chat_id = remote_id
        .lock()
        .expect("remote ID state lock")
        .clone()
        .expect("successful upstream create returned a remote ID");
    let listed_chats = remote_client
        .list_chats()
        .await
        .expect("read authenticated chat list after the create");
    let exact_matches = listed_chats
        .iter()
        .filter(|chat| chat.get("id").and_then(Value::as_str) == Some(remote_chat_id.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        exact_matches.len(),
        1,
        "created remote chat should appear exactly once"
    );
    assert_eq!(openwebui_chat_title(exact_matches[0]), Some(title.as_str()));

    let stored = app
        .load_conversation(conversation_id)
        .expect("load the local conversation")
        .expect("local conversation remains present");
    assert!(
        stored.remote_mappings.is_empty(),
        "ambiguous create guessed a mapping"
    );
    assert_eq!(stored.title, title);
    assert_eq!(stored.messages.len(), 2);
    assert_eq!(
        stored.messages[0].content_blocks,
        vec![ContentBlock::Text(
            "Disposable remote-create response-loss probe; safe to delete.".into(),
        )]
    );
    let first_status = app
        .openwebui_sync_status(instance.id, conversation_id)
        .expect("read first queue status")
        .expect("queue status exists");
    assert_eq!(first_status.state, SyncQueueState::Conflict);
    assert!(first_status
        .last_error
        .as_deref()
        .is_some_and(|error| error.contains("unknown")));
    assert_eq!(first_status.id, queued.id);
    assert_eq!(first_status.generation, queued.generation);

    drop(app);
    let repository = SqliteRepository::open(&database_path).expect("reopen isolated repository");
    assert!(repository
        .remote_create_started(queued.id)
        .expect("read durable create marker"));
    drop(repository);

    let mut reopened = AppCore::open(&database_path).expect("reopen app core after response loss");
    assert!(
        reopened
            .process_next_openwebui_sync(instance.id, 30_000)
            .await
            .expect("retry check after restart")
            .is_none(),
        "Conflict must not be claimed after restart"
    );
    let reopened_status = reopened
        .openwebui_sync_status(instance.id, conversation_id)
        .expect("read queue status after restart")
        .expect("queue status remains present");
    assert_eq!(reopened_status.state, SyncQueueState::Conflict);
    assert_eq!(reopened_status.generation, queued.generation);
    assert_eq!(
        proxy.create_attempts(),
        1,
        "restart issued a duplicate create POST"
    );
    assert_eq!(
        proxy.rejected_unexpected(),
        0,
        "proxy rejected an unexpected request"
    );
    drop(reopened);

    cleanup
        .cleanup_now()
        .await
        .expect("delete and verify absence of only the disposable remote chat");
}

#[tokio::test]
#[ignore = "requires OWUI_API_KEY, live network, and unlocked Secret Service; creates and deletes one disposable chat"]
async fn live_mapped_update_retries_after_injected_503_and_appcore_restart() {
    if live_tests_disabled() {
        return;
    }
    run_live_mapped_update_retry(ProxyMode::InjectMappedUpdate503).await;
}

#[tokio::test]
#[ignore = "requires OWUI_API_KEY, live network, and unlocked Secret Service; creates and deletes one disposable chat"]
async fn live_mapped_update_retries_after_connection_drop_and_appcore_restart() {
    if live_tests_disabled() {
        return;
    }
    run_live_mapped_update_retry(ProxyMode::InjectMappedUpdateDisconnect).await;
}

async fn run_live_mapped_update_retry(mode: ProxyMode) {
    if live_tests_disabled() {
        return;
    }
    let api_key = std::env::var("OWUI_API_KEY").expect("OWUI_API_KEY is required");
    let upstream_base_url =
        std::env::var("OWUI_BASE_URL").unwrap_or_else(|_| DEFAULT_BASE_URL.to_owned());
    let initial_title = format!("Disposable mapped outage probe {}", Uuid::new_v4());
    let updated_title = format!("{initial_title} after retry");
    let remote_client = Arc::new(
        OpenWebUiClient::new(
            &upstream_base_url,
            OpenWebUiAuth::ApiKey(SecretValue::new(api_key.clone())),
        )
        .expect("valid live OpenWebUI base URL"),
    );
    let remote_id = Arc::new(Mutex::new(None));
    let mut cleanup = CapturedRemoteChatCleanup::new(
        remote_client.clone(),
        upstream_base_url.clone(),
        Arc::new(SecretValue::new(api_key.clone())),
        initial_title.clone(),
        remote_id.clone(),
    );
    let proxy = ResponseDroppingProxy::start(
        mode,
        upstream_base_url.clone(),
        initial_title.clone(),
        Some(updated_title.clone()),
        remote_id.clone(),
    )
    .expect("start bounded mapped-update fault-injection proxy");

    let database_path = std::env::temp_dir().join(format!(
        "omarchy-live-update-outage-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _database_cleanup = TemporaryDatabase(database_path.clone());
    let mut app = AppCore::open(&database_path).expect("open isolated live-test database");
    let instance = app
        .save_openwebui_instance(
            "Live mapped-update outage probe",
            proxy.base_url(),
            OpenWebUiAuth::ApiKey(SecretValue::new(api_key)),
        )
        .expect("save disposable test instance");
    let _credential_cleanup = CredentialCleanup(instance.credential_id);
    let mut conversation = app
        .create_conversation(initial_title.clone())
        .expect("create isolated conversation");
    app.append_message(
        &mut conversation,
        None,
        MessageRole::User,
        vec![ContentBlock::Text(
            "Disposable mapped-update retry probe; safe to delete.".into(),
        )],
        None,
        None,
    )
    .expect("append synthetic user message");
    let conversation_id = conversation.id;
    app.attach_conversation_to_instance(conversation_id, instance.id)
        .expect("enable sync for the disposable conversation");
    let baseline_upload = app
        .process_next_openwebui_sync(instance.id, 30_000)
        .await
        .expect("process baseline upload")
        .expect("baseline upload should be claimed");
    assert_eq!(baseline_upload.state, SyncQueueState::Completed);

    let baseline = app
        .load_conversation(conversation_id)
        .expect("load baseline conversation")
        .expect("baseline conversation remains present");
    let remote_chat_id = baseline.remote_mappings[&instance.id.to_string()].clone();
    let baseline_remote = remote_client
        .get_chat(&remote_chat_id)
        .await
        .expect("read the created remote chat");
    assert_eq!(
        openwebui_chat_title(&baseline_remote),
        Some(initial_title.as_str())
    );

    app.rename_conversation(conversation_id, &updated_title)
        .expect("queue a mapped remote title update");
    let first_update = app
        .process_next_openwebui_sync(instance.id, 30_000)
        .await
        .expect("process mapped update with injected transient fault")
        .expect("mapped update should be claimed");
    assert_eq!(first_update.state, SyncQueueState::Pending);
    assert_eq!(first_update.attempt_count, 1);
    match mode {
        ProxyMode::InjectMappedUpdate503 => {
            assert!(first_update
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("503")));
            assert!(proxy.injected_update_503());
        }
        ProxyMode::InjectMappedUpdateDisconnect => {
            assert_eq!(
                first_update.last_error.as_deref(),
                Some("Open WebUI connection unavailable")
            );
            assert!(proxy.injected_update_disconnect());
        }
        ProxyMode::DropCreateResponse => unreachable!(),
    }
    assert_eq!(proxy.update_attempts(), 1);
    assert_eq!(proxy.forwarded_updates(), 0);
    assert_eq!(proxy.rejected_update_posts(), 0);
    assert_eq!(proxy.rejected_unexpected(), 0);
    assert_eq!(proxy.worker_error(), None);

    let remote_after_failure = remote_client
        .get_chat(&remote_chat_id)
        .await
        .expect("verify real remote state was unchanged by the local fault");
    assert_eq!(
        openwebui_chat_title(&remote_after_failure),
        Some(initial_title.as_str())
    );
    let pending = app
        .openwebui_sync_status(instance.id, conversation_id)
        .expect("read pending sync status")
        .expect("pending status remains present");
    assert_eq!(pending.state, SyncQueueState::Pending);
    assert_eq!(pending.id, first_update.id);
    drop(app);

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock after epoch")
        .as_millis() as i64;
    let retry_delay_ms = pending.next_attempt_at_ms.saturating_sub(now_ms).max(0) as u64;
    assert!(
        retry_delay_ms <= 10_000,
        "unexpectedly long sync retry delay"
    );
    tokio::time::sleep(Duration::from_millis(retry_delay_ms + 25)).await;

    let mut reopened =
        AppCore::open(&database_path).expect("reopen AppCore after transient update failure");
    let completed = reopened
        .process_next_openwebui_sync(instance.id, 30_000)
        .await
        .expect("retry mapped update after restart")
        .expect("pending mapped update should be claimed after its retry time");
    assert_eq!(completed.id, first_update.id);
    assert_eq!(completed.state, SyncQueueState::Completed);
    assert_eq!(completed.attempt_count, 2);
    assert_eq!(
        proxy.injected_update_503(),
        matches!(mode, ProxyMode::InjectMappedUpdate503)
    );
    assert_eq!(
        proxy.injected_update_disconnect(),
        matches!(mode, ProxyMode::InjectMappedUpdateDisconnect)
    );
    assert_eq!(proxy.update_attempts(), 2);
    assert_eq!(proxy.forwarded_updates(), 1);
    assert_eq!(proxy.rejected_update_posts(), 0);
    assert_eq!(proxy.create_attempts(), 1);
    assert_eq!(proxy.rejected_unexpected(), 0);
    assert_eq!(proxy.worker_error(), None);

    let completed_local = reopened
        .load_conversation(conversation_id)
        .expect("load completed local conversation")
        .expect("local conversation remains present");
    assert_eq!(completed_local.title, updated_title);
    let completed_remote = remote_client
        .get_chat(&remote_chat_id)
        .await
        .expect("read remote chat after retry");
    assert_eq!(
        openwebui_chat_title(&completed_remote),
        Some(updated_title.as_str())
    );
    drop(reopened);

    cleanup
        .cleanup_now()
        .await
        .expect("delete and verify absence of only the disposable remote chat");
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
