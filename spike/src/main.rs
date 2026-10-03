use hybrid_spike::{
    openwebui_search_request, parse_chat_completion, to_openai_messages, to_openwebui_chat,
    to_openwebui_chat_with_mappings, Conversation, LocalStore, Message, Role,
};
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::error::Error;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const OWUI_BASE: &str = "https://chat.mmb2.click";
const DIRECT_BASE: &str = "https://ollama.com/v1";
const DIRECT_MODEL: &str = "nemotron-3-nano:30b-cloud";
const OWUI_MODEL: &str = "nemotron-3-nano:30b";
const SYNC_BACKEND: &str = "openwebui.chat.mmb2.click";

fn main() {
    if let Err(error) = run() {
        eprintln!("hybrid-spike failed: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    match args.next() {
        Some(command) if command == "pull" => {
            let remote_id = args
                .next()
                .ok_or("usage: hybrid-spike pull <remote-chat-id> [expected-user-text]")?;
            let expected = args.collect::<Vec<_>>().join(" ");
            pull_chat(
                &remote_id,
                (!expected.is_empty()).then_some(expected.as_str()),
            )
        }
        Some(command) if command == "search" => {
            let remote_id = args
                .next()
                .ok_or("usage: hybrid-spike search <remote-chat-id> <prompt>")?;
            let prompt = args.collect::<Vec<_>>().join(" ");
            if prompt.trim().is_empty() {
                return Err("search command requires a prompt".into());
            }
            search_continue(&remote_id, &prompt)
        }
        Some(command) if command == "direct" => {
            let remote_id = args
                .next()
                .ok_or("usage: hybrid-spike direct <remote-chat-id> <prompt>")?;
            let prompt = args.collect::<Vec<_>>().join(" ");
            if prompt.trim().is_empty() {
                return Err("direct command requires a prompt".into());
            }
            direct_continue(&remote_id, &prompt)
        }
        Some(command) if command == "seed" => run_seed(args.collect::<Vec<_>>().join(" ")),
        Some(first) => run_seed(
            std::iter::once(first)
                .chain(args)
                .collect::<Vec<_>>()
                .join(" "),
        ),
        None => run_seed(String::new()),
    }
}

fn run_seed(prompt: String) -> Result<(), Box<dyn Error>> {
    let env_contents = read_env_contents()?;
    let api_key = configured_value("OLLAMA_API_KEY", &env_contents)?;
    let email = configured_value("OWUI_USER", &env_contents)?;
    let password = configured_value("OWUI_PW", &env_contents)?;
    let prompt = if prompt.trim().is_empty() {
        "What is 2 + 2? Reply in one short sentence.".to_owned()
    } else {
        prompt
    };
    let direct = Client::new();
    let answer = direct_completion(&direct, &api_key, &prompt)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    let user_id = Uuid::new_v4().to_string();
    let assistant_id = Uuid::new_v4().to_string();
    let conversation_id = Uuid::new_v4().to_string();
    let conversation = Conversation {
        id: conversation_id.clone(),
        title: format!("Hybrid spike {}", &conversation_id[..8]),
        current_id: assistant_id.clone(),
        messages: vec![
            Message {
                id: user_id.clone(),
                parent_id: None,
                child_ids: vec![assistant_id.clone()],
                role: Role::User,
                content: prompt,
                timestamp: now,
                sources: Vec::new(),
            },
            Message {
                id: assistant_id.clone(),
                parent_id: Some(user_id),
                child_ids: vec![],
                role: Role::Assistant,
                content: answer.clone(),
                timestamp: now + 1,
                sources: Vec::new(),
            },
        ],
    };

    let db_path = std::env::var_os("HYBRID_SPIKE_DB")
        .map(Into::into)
        .unwrap_or_else(|| std::env::temp_dir().join("hybrid-spike.sqlite3"));
    let mut store = LocalStore::open(db_path)?;
    store.save(&conversation)?;

    let web = Client::new();
    let token = openwebui_login(&web, OWUI_BASE, &email, &password)?;
    let payload = to_openwebui_chat(&conversation, OWUI_MODEL).map_err(std::io::Error::other)?;
    let created = web
        .post(format!("{OWUI_BASE}/api/v1/chats/new"))
        .bearer_auth(&token)
        .json(&payload)
        .send()?;
    if !created.status().is_success() {
        return Err(format!(
            "Open WebUI chat creation returned HTTP {}",
            created.status()
        )
        .into());
    }
    let created: Value = created.json()?;
    let remote_id = created
        .get("id")
        .and_then(Value::as_str)
        .ok_or("Open WebUI create response omitted chat id")?;
    store.map_remote(&conversation_id, SYNC_BACKEND, remote_id)?;

    let fetched = web
        .get(format!("{OWUI_BASE}/api/v1/chats/{remote_id}"))
        .bearer_auth(&token)
        .send()?;
    if !fetched.status().is_success() {
        return Err(format!("Open WebUI read-back returned HTTP {}", fetched.status()).into());
    }
    let fetched: Value = fetched.json()?;
    let remote_answer = fetched
        .pointer(&format!("/chat/history/messages/{assistant_id}/content"))
        .and_then(Value::as_str)
        .ok_or("read-back chat omitted the assistant response")?;
    if remote_answer != answer {
        return Err("Open WebUI read-back assistant content did not match local content".into());
    }
    println!("Direct provider: {DIRECT_MODEL} (HTTP 200)");
    println!("Open WebUI chat persisted and read back: {remote_id}");
    println!("Local conversation ID: {conversation_id}");
    println!("Verify in the official UI: {OWUI_BASE}/c/{remote_id}");
    Ok(())
}

fn search_continue(remote_chat_id: &str, prompt: &str) -> Result<(), Box<dyn Error>> {
    let env_contents = read_env_contents()?;
    let email = configured_value("OWUI_USER", &env_contents)?;
    let password = configured_value("OWUI_PW", &env_contents)?;
    let db_path = std::env::var_os("HYBRID_SPIKE_DB")
        .map(Into::into)
        .unwrap_or_else(|| std::env::temp_dir().join("hybrid-spike.sqlite3"));
    let mut store = LocalStore::open(&db_path)?;
    let local_conversation_id = store
        .conversation_id_for_remote(SYNC_BACKEND, remote_chat_id)?
        .ok_or("remote chat has no local conversation mapping")?;
    let mut conversation = store
        .load(&local_conversation_id)?
        .ok_or("mapped local conversation is missing")?;
    let parent_id = conversation.current_id.clone();
    let user_id = Uuid::new_v4().to_string();
    let assistant_id = Uuid::new_v4().to_string();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    {
        let parent = conversation
            .messages
            .iter_mut()
            .find(|message| message.id == parent_id)
            .ok_or("active local message is missing")?;
        parent.child_ids.push(user_id.clone());
    }
    conversation.messages.push(Message {
        id: user_id.clone(),
        parent_id: Some(parent_id),
        child_ids: Vec::new(),
        role: Role::User,
        content: prompt.to_owned(),
        timestamp: now,
        sources: Vec::new(),
    });
    conversation.current_id = user_id.clone();
    let provider_messages = to_openai_messages(&conversation).map_err(std::io::Error::other)?;
    store.save(&conversation)?;

    conversation
        .messages
        .iter_mut()
        .find(|message| message.id == user_id)
        .ok_or("new user message is missing")?
        .child_ids
        .push(assistant_id.clone());
    conversation.messages.push(Message {
        id: assistant_id.clone(),
        parent_id: Some(user_id),
        child_ids: Vec::new(),
        role: Role::Assistant,
        content: String::new(),
        timestamp: now + 1,
        sources: Vec::new(),
    });
    conversation.current_id = assistant_id.clone();
    store.save(&conversation)?;

    let mut local_to_remote = std::collections::HashMap::with_capacity(conversation.messages.len());
    for message in &conversation.messages {
        let remote_id = store
            .remote_message_id_for_local(&local_conversation_id, SYNC_BACKEND, &message.id)?
            .unwrap_or_else(|| message.id.clone());
        local_to_remote.insert(message.id.clone(), remote_id);
    }
    let payload = to_openwebui_chat_with_mappings(&conversation, OWUI_MODEL, &local_to_remote)
        .map_err(std::io::Error::other)?;
    let client = Client::new();
    let token = openwebui_login(&client, OWUI_BASE, &email, &password)?;
    let updated = client
        .post(format!("{OWUI_BASE}/api/v1/chats/{remote_chat_id}"))
        .bearer_auth(&token)
        .json(&payload)
        .send()?;
    if !updated.status().is_success() {
        return Err(format!(
            "Open WebUI placeholder update returned HTTP {}",
            updated.status()
        )
        .into());
    }

    let session_id = Uuid::new_v4().to_string();
    let request = openwebui_search_request(
        OWUI_MODEL,
        remote_chat_id,
        &assistant_id,
        &session_id,
        &provider_messages,
    );
    let started = client
        .post(format!("{OWUI_BASE}/api/chat/completions"))
        .bearer_auth(&token)
        .json(&request)
        .send()?;
    if !started.status().is_success() {
        return Err(format!(
            "Open WebUI search completion returned HTTP {}",
            started.status()
        )
        .into());
    }
    println!(
        "Native Open WebUI search request accepted: HTTP {}",
        started.status()
    );

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
    let mut previous_content = String::new();
    let mut stable_reads = 0_u8;
    loop {
        let fetched = client
            .get(format!("{OWUI_BASE}/api/v1/chats/{remote_chat_id}"))
            .bearer_auth(&token)
            .send()?;
        if !fetched.status().is_success() {
            return Err(
                format!("Open WebUI search poll returned HTTP {}", fetched.status()).into(),
            );
        }
        let chat: Value = fetched.json()?;
        let message = chat
            .pointer(&format!("/chat/history/messages/{assistant_id}"))
            .ok_or("search assistant placeholder disappeared from chat")?;
        let content = message
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !content.is_empty() && content == previous_content {
            stable_reads = stable_reads.saturating_add(1);
        } else {
            stable_reads = 0;
        }
        let done = message
            .get("done")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if done || (!content.is_empty() && stable_reads >= 12) {
            break;
        }
        if std::time::Instant::now() >= deadline {
            return Err("timed out waiting for Open WebUI search completion".into());
        }
        previous_content = content.to_owned();
        std::thread::sleep(std::time::Duration::from_secs(1));
    }

    pull_chat(remote_chat_id, Some(prompt))?;
    let store = LocalStore::open(db_path)?;
    let imported = store
        .load(&local_conversation_id)?
        .ok_or("search conversation disappeared from local store")?;
    let assistant = imported
        .messages
        .iter()
        .find(|message| message.id == imported.current_id)
        .ok_or("pulled search assistant message is missing")?;
    if assistant.sources.is_empty() {
        return Err("Open WebUI search response imported without structured sources".into());
    }
    println!(
        "Local search response stored with {} source(s)",
        assistant.sources.len()
    );
    Ok(())
}

fn direct_continue(remote_chat_id: &str, prompt: &str) -> Result<(), Box<dyn Error>> {
    let env_contents = read_env_contents()?;
    let api_key = configured_value("OLLAMA_API_KEY", &env_contents)?;
    let email = configured_value("OWUI_USER", &env_contents)?;
    let password = configured_value("OWUI_PW", &env_contents)?;
    let db_path = std::env::var_os("HYBRID_SPIKE_DB")
        .map(Into::into)
        .unwrap_or_else(|| std::env::temp_dir().join("hybrid-spike.sqlite3"));
    let mut store = LocalStore::open(db_path)?;
    let local_conversation_id = store
        .conversation_id_for_remote(SYNC_BACKEND, remote_chat_id)?
        .ok_or("remote chat has no local conversation mapping")?;
    let mut conversation = store
        .load(&local_conversation_id)?
        .ok_or("mapped local conversation is missing")?;
    let parent_id = conversation.current_id.clone();
    let user_id = Uuid::new_v4().to_string();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    let parent = conversation
        .messages
        .iter_mut()
        .find(|message| message.id == parent_id)
        .ok_or("active local message is missing")?;
    parent.child_ids.push(user_id.clone());
    conversation.messages.push(Message {
        id: user_id.clone(),
        parent_id: Some(parent_id),
        child_ids: Vec::new(),
        role: Role::User,
        content: prompt.to_owned(),
        timestamp: now,
        sources: Vec::new(),
    });
    conversation.current_id = user_id.clone();
    store.save(&conversation)?;

    let provider_messages = to_openai_messages(&conversation).map_err(std::io::Error::other)?;
    let direct = Client::new();
    let answer = direct_conversation_completion(&direct, &api_key, &provider_messages)?;
    let assistant_id = Uuid::new_v4().to_string();
    conversation
        .messages
        .iter_mut()
        .find(|message| message.id == user_id)
        .ok_or("new user message is missing")?
        .child_ids
        .push(assistant_id.clone());
    conversation.messages.push(Message {
        id: assistant_id.clone(),
        parent_id: Some(user_id.clone()),
        child_ids: Vec::new(),
        role: Role::Assistant,
        content: answer.clone(),
        timestamp: now + 1,
        sources: Vec::new(),
    });
    conversation.current_id = assistant_id.clone();
    store.save(&conversation)?;

    let mut local_to_remote = std::collections::HashMap::with_capacity(conversation.messages.len());
    for message in &conversation.messages {
        let remote_id = store
            .remote_message_id_for_local(&local_conversation_id, SYNC_BACKEND, &message.id)?
            .unwrap_or_else(|| message.id.clone());
        local_to_remote.insert(message.id.clone(), remote_id);
    }
    let payload = to_openwebui_chat_with_mappings(&conversation, OWUI_MODEL, &local_to_remote)
        .map_err(std::io::Error::other)?;

    let web = Client::new();
    let token = openwebui_login(&web, OWUI_BASE, &email, &password)?;
    let updated = web
        .post(format!("{OWUI_BASE}/api/v1/chats/{remote_chat_id}"))
        .bearer_auth(&token)
        .json(&payload)
        .send()?;
    if !updated.status().is_success() {
        return Err(format!("Open WebUI chat update returned HTTP {}", updated.status()).into());
    }
    let readback = web
        .get(format!("{OWUI_BASE}/api/v1/chats/{remote_chat_id}"))
        .bearer_auth(&token)
        .send()?;
    if !readback.status().is_success() {
        return Err(format!(
            "Open WebUI update read-back returned HTTP {}",
            readback.status()
        )
        .into());
    }
    let readback: Value = readback.json()?;
    let remote_assistant_id = &local_to_remote[&assistant_id];
    let remote_answer = readback
        .pointer(&format!(
            "/chat/history/messages/{remote_assistant_id}/content"
        ))
        .and_then(Value::as_str)
        .ok_or("updated Open WebUI chat omitted the direct assistant response")?;
    if remote_answer != answer {
        return Err("Open WebUI update read-back did not match direct response".into());
    }
    store.map_message_remote(
        &local_conversation_id,
        SYNC_BACKEND,
        &user_id,
        &local_to_remote[&user_id],
    )?;
    store.map_message_remote(
        &local_conversation_id,
        SYNC_BACKEND,
        &assistant_id,
        remote_assistant_id,
    )?;
    println!("Direct continuation: {DIRECT_MODEL} (HTTP 200)");
    println!("Local messages: {}", conversation.messages.len());
    println!("Open WebUI update: HTTP {}", updated.status());
    println!("Open WebUI read-back matched direct answer: true");
    Ok(())
}

fn pull_chat(remote_chat_id: &str, expected_user_text: Option<&str>) -> Result<(), Box<dyn Error>> {
    let env_contents = read_env_contents()?;
    let email = configured_value("OWUI_USER", &env_contents)?;
    let password = configured_value("OWUI_PW", &env_contents)?;
    let client = Client::new();
    let token = openwebui_login(&client, OWUI_BASE, &email, &password)?;
    let db_path = std::env::var_os("HYBRID_SPIKE_DB")
        .map(Into::into)
        .unwrap_or_else(|| std::env::temp_dir().join("hybrid-spike.sqlite3"));
    let mut store = LocalStore::open(db_path)?;
    let local_conversation_id = store
        .conversation_id_for_remote(SYNC_BACKEND, remote_chat_id)?
        .ok_or("remote chat has no local conversation mapping")?;
    let existing = store
        .load(&local_conversation_id)?
        .ok_or("mapped local conversation is missing")?;

    let response = client
        .get(format!("{OWUI_BASE}/api/v1/chats/{remote_chat_id}"))
        .bearer_auth(&token)
        .send()?;
    if !response.status().is_success() {
        return Err(format!("Open WebUI chat fetch returned HTTP {}", response.status()).into());
    }
    let remote: Value = response.json()?;
    let chat = remote.get("chat").unwrap_or(&remote);
    let remote_messages = chat
        .pointer("/history/messages")
        .and_then(Value::as_object)
        .ok_or("Open WebUI chat fetch omitted history.messages")?;
    let mut remote_to_local = std::collections::HashMap::with_capacity(remote_messages.len());
    for (map_id, wire) in remote_messages {
        let remote_message_id = wire.get("id").and_then(Value::as_str).unwrap_or(map_id);
        let local_message_id = store
            .local_message_id_for_remote(&local_conversation_id, SYNC_BACKEND, remote_message_id)?
            .or_else(|| {
                existing
                    .messages
                    .iter()
                    .find(|message| message.id == remote_message_id)
                    .map(|message| message.id.clone())
            })
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        remote_to_local.insert(remote_message_id.to_owned(), local_message_id);
    }
    let conversation =
        hybrid_spike::from_openwebui_chat(&remote, &local_conversation_id, &remote_to_local)
            .map_err(std::io::Error::other)?;
    store.save(&conversation)?;
    for (remote_id, local_id) in &remote_to_local {
        store.map_message_remote(&local_conversation_id, SYNC_BACKEND, local_id, remote_id)?;
    }
    let saved = store
        .load(&local_conversation_id)?
        .ok_or("conversation disappeared after save")?;
    let message_count = saved.messages.len();
    let expected_found = expected_user_text.is_none_or(|expected| {
        saved
            .messages
            .iter()
            .any(|message| matches!(message.role, Role::User) && message.content == expected)
    });
    if !expected_found {
        return Err("requested user text was not present in the locally saved conversation".into());
    }
    println!("Remote chat pulled: {remote_chat_id}");
    println!("Local conversation: {}", saved.id);
    println!("SQLite messages: {message_count}");
    println!("Expected user text present locally: {expected_found}");
    println!("Active local message: {}", saved.current_id);
    Ok(())
}

fn read_env_contents() -> Result<String, Box<dyn Error>> {
    let path = std::path::Path::new(".env");
    match std::fs::metadata(path) {
        Ok(metadata) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if metadata.permissions().mode() & 0o077 != 0 {
                    return Err(".env permissions must be 0600 or stricter".into());
                }
            }
            Ok(std::fs::read_to_string(path)?)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error.into()),
    }
}

fn configured_value(name: &str, env_contents: &str) -> Result<String, Box<dyn Error>> {
    if let Ok(value) = std::env::var(name) {
        if !value.trim().is_empty() {
            return Ok(value);
        }
    }
    hybrid_spike::parse_env_value(env_contents, name)
        .ok_or_else(|| format!("{name} not found in environment or protected .env").into())
}

fn direct_completion(client: &Client, key: &str, prompt: &str) -> Result<String, Box<dyn Error>> {
    let response = client
        .post(format!("{DIRECT_BASE}/chat/completions"))
        .bearer_auth(key)
        .json(&json!({
            "model": DIRECT_MODEL,
            "messages": [{"role": "user", "content": prompt}],
            "stream": false,
        }))
        .send()?;
    if !response.status().is_success() {
        return Err(format!("direct provider returned HTTP {}", response.status()).into());
    }
    let body: Value = response.json()?;
    let content = parse_chat_completion(&body).map_err(std::io::Error::other)?;
    Ok(content)
}

fn direct_conversation_completion(
    client: &Client,
    key: &str,
    messages: &[Value],
) -> Result<String, Box<dyn Error>> {
    let response = client
        .post(format!("{DIRECT_BASE}/chat/completions"))
        .bearer_auth(key)
        .json(&json!({
            "model": DIRECT_MODEL,
            "messages": messages,
            "stream": false,
        }))
        .send()?;
    if !response.status().is_success() {
        return Err(format!("direct provider returned HTTP {}", response.status()).into());
    }
    let body: Value = response.json()?;
    let content = parse_chat_completion(&body).map_err(std::io::Error::other)?;
    Ok(content)
}

fn openwebui_login(
    client: &Client,
    base: &str,
    email: &str,
    password: &str,
) -> Result<String, Box<dyn Error>> {
    let response = client
        .post(format!("{base}/api/v1/auths/signin"))
        .json(&json!({"email": email, "password": password}))
        .send()?;
    if !response.status().is_success() {
        return Err(format!("Open WebUI sign-in returned HTTP {}", response.status()).into());
    }
    let body: Value = response.json()?;
    body.get("token")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "Open WebUI sign-in response omitted bearer token".into())
}
