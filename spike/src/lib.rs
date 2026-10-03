use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::error::Error;
use std::path::Path;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub snippet: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub parent_id: Option<String>,
    #[serde(rename = "childrenIds")]
    pub child_ids: Vec<String>,
    pub role: Role,
    pub content: String,
    pub timestamp: i64,
    #[serde(default)]
    pub sources: Vec<Source>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub current_id: String,
    pub messages: Vec<Message>,
}

pub fn parse_env_value(contents: &str, wanted: &str) -> Option<String> {
    for raw in contents.lines() {
        let mut line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("export ") {
            line = rest.trim_start();
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name.trim() != wanted {
            continue;
        }
        let value = value.trim();
        let unquoted = if (value.starts_with('\"') && value.ends_with('\"'))
            || (value.starts_with('\'') && value.ends_with('\''))
        {
            &value[1..value.len() - 1]
        } else {
            value
        };
        if !unquoted.is_empty() {
            return Some(unquoted.to_owned());
        }
    }
    None
}

pub fn openwebui_search_request(
    model: &str,
    chat_id: &str,
    assistant_id: &str,
    session_id: &str,
    messages: &[Value],
) -> Value {
    json!({
        "model": model,
        "messages": messages,
        "stream": true,
        "chat_id": chat_id,
        "id": assistant_id,
        "session_id": session_id,
        "features": { "web_search": true }
    })
}

pub fn parse_chat_completion(response: &Value) -> Result<String, String> {
    response
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .and_then(|choice| choice.get("message"))
        .and_then(|message| message.get("content"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "chat completion has no assistant content".to_owned())
}

pub fn to_openai_messages(conversation: &Conversation) -> Result<Vec<Value>, String> {
    let by_id = conversation
        .messages
        .iter()
        .map(|message| (message.id.as_str(), message))
        .collect::<HashMap<_, _>>();
    let mut branch = Vec::new();
    let mut visited = HashSet::new();
    let mut current = *by_id
        .get(conversation.current_id.as_str())
        .ok_or_else(|| "active branch message is missing".to_owned())?;
    loop {
        if !visited.insert(current.id.as_str()) {
            return Err("cycle in conversation parent chain".into());
        }
        branch.push(current);
        let Some(parent_id) = current.parent_id.as_deref() else {
            break;
        };
        current = *by_id
            .get(parent_id)
            .ok_or_else(|| format!("missing parent in active branch: {parent_id}"))?;
    }
    branch.reverse();
    branch
        .into_iter()
        .map(|message| {
            let role = match message.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            Ok(json!({"role": role, "content": message.content}))
        })
        .collect()
}

pub fn to_openwebui_chat(conversation: &Conversation, model: &str) -> Result<Value, String> {
    to_openwebui_chat_with_mappings(conversation, model, &HashMap::new())
}

pub fn to_openwebui_chat_with_mappings(
    conversation: &Conversation,
    model: &str,
    local_to_remote: &HashMap<String, String>,
) -> Result<Value, String> {
    let mut by_id = BTreeMap::new();
    let mut ids = HashSet::new();
    for message in &conversation.messages {
        if !ids.insert(message.id.as_str()) {
            return Err(format!("duplicate message id: {}", message.id));
        }
        by_id.insert(message.id.as_str(), message);
    }
    if !by_id.contains_key(conversation.current_id.as_str()) {
        return Err("active branch message is missing".into());
    }
    for message in &conversation.messages {
        if message
            .parent_id
            .as_deref()
            .is_some_and(|id| !by_id.contains_key(id))
        {
            return Err(format!("missing parent for message: {}", message.id));
        }
        if message
            .child_ids
            .iter()
            .any(|id| !by_id.contains_key(id.as_str()))
        {
            return Err(format!("missing child for message: {}", message.id));
        }
    }

    let history_messages = conversation
        .messages
        .iter()
        .map(|message| {
            let remote_id = local_to_remote.get(&message.id).unwrap_or(&message.id);
            let remote_parent = message
                .parent_id
                .as_ref()
                .map(|id| local_to_remote.get(id).unwrap_or(id));
            let remote_children = message
                .child_ids
                .iter()
                .map(|id| local_to_remote.get(id).unwrap_or(id))
                .collect::<Vec<_>>();
            let mut wire = serde_json::to_value(message).expect("message serializes");
            wire["id"] = json!(remote_id);
            wire["parentId"] = json!(remote_parent);
            wire["childrenIds"] = json!(remote_children);
            if matches!(message.role, Role::Assistant) {
                wire["model"] = json!(model);
                wire["modelName"] = json!(model);
                wire["done"] = json!(true);
            }
            (remote_id.clone(), wire)
        })
        .collect::<serde_json::Map<_, _>>();
    let flat_messages = conversation
        .messages
        .iter()
        .map(|message| {
            let remote_id = local_to_remote.get(&message.id).unwrap_or(&message.id);
            history_messages[remote_id].clone()
        })
        .collect::<Vec<_>>();
    let remote_current_id = local_to_remote
        .get(&conversation.current_id)
        .unwrap_or(&conversation.current_id);

    Ok(json!({
        "chat": {
            "title": conversation.title,
            "models": [model],
            "messages": flat_messages,
            "history": {
                "currentId": remote_current_id,
                "messages": history_messages,
            },
        },
        "meta": {},
        "pinned": false,
        "folder_id": null,
    }))
}

pub fn from_openwebui_chat(
    response: &Value,
    local_conversation_id: &str,
    remote_to_local: &HashMap<String, String>,
) -> Result<Conversation, String> {
    let chat = response.get("chat").unwrap_or(response);
    let history = chat
        .get("history")
        .ok_or_else(|| "Open WebUI chat has no history".to_owned())?;
    let current_remote_id = history
        .get("currentId")
        .or_else(|| history.get("current_id"))
        .and_then(Value::as_str)
        .ok_or_else(|| "Open WebUI history has no current message id".to_owned())?;
    let remote_messages = history
        .get("messages")
        .and_then(Value::as_object)
        .ok_or_else(|| "Open WebUI history messages are not an object".to_owned())?;
    let mut messages = Vec::with_capacity(remote_messages.len());

    for (map_id, wire) in remote_messages {
        let remote_id = wire.get("id").and_then(Value::as_str).unwrap_or(map_id);
        let local_id = remote_to_local
            .get(remote_id)
            .ok_or_else(|| format!("missing local mapping for remote message {remote_id}"))?;
        let role = match wire.get("role").and_then(Value::as_str) {
            Some("user") => Role::User,
            Some("assistant") => Role::Assistant,
            _ => {
                return Err(format!(
                    "unsupported Open WebUI role for message {remote_id}"
                ))
            }
        };
        let content = wire
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("message {remote_id} has non-text content"))?;
        let parent_id = wire
            .get("parentId")
            .or_else(|| wire.get("parent_id"))
            .and_then(Value::as_str)
            .map(|id| {
                remote_to_local
                    .get(id)
                    .cloned()
                    .ok_or_else(|| format!("missing local mapping for parent {id}"))
            })
            .transpose()?;
        let child_ids = wire
            .get("childrenIds")
            .or_else(|| wire.get("child_ids"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|child| {
                let id = child
                    .as_str()
                    .ok_or_else(|| format!("message {remote_id} has a non-string child id"))?;
                remote_to_local
                    .get(id)
                    .cloned()
                    .ok_or_else(|| format!("missing local mapping for child {id}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let timestamp = wire
            .get("timestamp")
            .and_then(Value::as_i64)
            .or_else(|| {
                wire.get("timestamp")
                    .and_then(Value::as_f64)
                    .map(|v| v as i64)
            })
            .unwrap_or_default();

        messages.push(Message {
            id: local_id.clone(),
            parent_id,
            child_ids,
            role,
            content: content.to_owned(),
            timestamp,
            sources: extract_message_sources(wire),
        });
    }
    messages.sort_by(|left, right| {
        left.timestamp
            .cmp(&right.timestamp)
            .then_with(|| left.id.cmp(&right.id))
    });
    let current_id = remote_to_local
        .get(current_remote_id)
        .ok_or_else(|| format!("missing local mapping for active message {current_remote_id}"))?
        .clone();
    let title = chat
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Imported conversation")
        .to_owned();
    Ok(Conversation {
        id: local_conversation_id.to_owned(),
        title,
        current_id,
        messages,
    })
}

fn extract_sources(value: Option<&Value>) -> Vec<Source> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let nested = entry.get("source").unwrap_or(entry);
            let url = nested
                .get("url")
                .or_else(|| nested.get("link"))
                .or_else(|| entry.get("url"))
                .or_else(|| entry.get("link"))
                .and_then(Value::as_str)?
                .to_owned();
            if url.is_empty() {
                return None;
            }
            let title = entry
                .get("title")
                .or_else(|| nested.get("title"))
                .or_else(|| entry.get("name"))
                .and_then(Value::as_str)
                .filter(|title| !title.is_empty())
                .unwrap_or(&url)
                .to_owned();
            let snippet = entry
                .get("snippet")
                .or_else(|| entry.get("description"))
                .or_else(|| nested.get("snippet"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            Some(Source {
                title,
                url,
                snippet,
            })
        })
        .collect()
}

fn extract_message_sources(message: &Value) -> Vec<Source> {
    let mut sources = extract_sources(message.get("sources"));
    let Some(output) = message.get("output").and_then(Value::as_array) else {
        return sources;
    };
    let search_call_ids = output
        .iter()
        .filter(|entry| {
            entry.get("type").and_then(Value::as_str) == Some("function_call")
                && entry.get("name").and_then(Value::as_str) == Some("search_web")
                && entry.get("status").and_then(Value::as_str) == Some("completed")
        })
        .filter_map(|entry| entry.get("call_id").and_then(Value::as_str))
        .map(str::to_owned)
        .collect::<HashSet<_>>();
    if search_call_ids.is_empty() {
        return sources;
    }
    for entry in output.iter().filter(|entry| {
        entry.get("type").and_then(Value::as_str) == Some("function_call_output")
            && entry.get("status").and_then(Value::as_str) == Some("completed")
    }) {
        let Some(call_id) = entry.get("call_id").and_then(Value::as_str) else {
            continue;
        };
        if !search_call_ids.contains(call_id) {
            continue;
        }
        match entry.get("output") {
            Some(Value::Array(blocks)) => {
                for block in blocks {
                    let Some(text) = block.get("text").and_then(Value::as_str) else {
                        continue;
                    };
                    if let Ok(parsed) = serde_json::from_str::<Value>(text) {
                        let results = parsed.get("results").unwrap_or(&parsed);
                        sources.extend(extract_sources(Some(results)));
                    }
                }
            }
            Some(Value::String(text)) => {
                if let Ok(parsed) = serde_json::from_str::<Value>(text) {
                    let results = parsed.get("results").unwrap_or(&parsed);
                    sources.extend(extract_sources(Some(results)));
                }
            }
            _ => {}
        }
    }
    let mut seen_urls = HashSet::new();
    sources.retain(|source| seen_urls.insert(source.url.clone()));
    sources
}

pub struct LocalStore {
    connection: Connection,
}

impl LocalStore {
    pub fn in_memory() -> rusqlite::Result<Self> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    pub fn open(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        Self::from_connection(Connection::open(path)?)
    }

    fn from_connection(connection: Connection) -> rusqlite::Result<Self> {
        connection.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS conversations (
                 id TEXT PRIMARY KEY NOT NULL,
                 title TEXT NOT NULL,
                 current_id TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS messages (
                 id TEXT PRIMARY KEY NOT NULL,
                 conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
                 parent_id TEXT,
                 child_ids_json TEXT NOT NULL,
                 role TEXT NOT NULL CHECK(role IN ('user', 'assistant')),
                 content TEXT NOT NULL,
                 timestamp INTEGER NOT NULL,
                 sources_json TEXT NOT NULL DEFAULT '[]'
             );
             CREATE TABLE IF NOT EXISTS remote_mappings (
                 conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
                 backend TEXT NOT NULL,
                 remote_id TEXT NOT NULL,
                 PRIMARY KEY(conversation_id, backend),
                 UNIQUE(backend, remote_id)
             );
             CREATE TABLE IF NOT EXISTS message_remote_mappings (
                 conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
                 backend TEXT NOT NULL,
                 local_message_id TEXT NOT NULL,
                 remote_message_id TEXT NOT NULL,
                 PRIMARY KEY(conversation_id, backend, local_message_id),
                 UNIQUE(backend, remote_message_id)
             );",
        )?;
        let has_sources_column = {
            let mut statement = connection.prepare("PRAGMA table_info(messages)")?;
            let columns = statement
                .query_map([], |row| row.get::<_, String>(1))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            columns.iter().any(|column| column == "sources_json")
        };
        if !has_sources_column {
            connection.execute(
                "ALTER TABLE messages ADD COLUMN sources_json TEXT NOT NULL DEFAULT '[]'",
                [],
            )?;
        }
        Ok(Self { connection })
    }

    pub fn save(&mut self, conversation: &Conversation) -> Result<(), Box<dyn Error>> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO conversations(id,title,current_id) VALUES (?1,?2,?3)
             ON CONFLICT(id) DO UPDATE SET title=excluded.title,current_id=excluded.current_id",
            params![conversation.id, conversation.title, conversation.current_id],
        )?;
        transaction.execute(
            "DELETE FROM messages WHERE conversation_id=?1",
            [&conversation.id],
        )?;
        for message in &conversation.messages {
            let role = match message.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            transaction.execute(
                "INSERT INTO messages(id,conversation_id,parent_id,child_ids_json,role,content,timestamp,sources_json)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![message.id, conversation.id, message.parent_id,
                    serde_json::to_string(&message.child_ids)?, role, message.content, message.timestamp,
                    serde_json::to_string(&message.sources)?],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn load(&self, id: &str) -> Result<Option<Conversation>, Box<dyn Error>> {
        let Some((id, title, current_id)) = self
            .connection
            .query_row(
                "SELECT id,title,current_id FROM conversations WHERE id=?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
        else {
            return Ok(None);
        };
        let mut statement = self.connection.prepare(
            "SELECT id,parent_id,child_ids_json,role,content,timestamp,sources_json
             FROM messages WHERE conversation_id=?1 ORDER BY timestamp,id",
        )?;
        let rows = statement.query_map([&id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, String>(6)?,
            ))
        })?;
        let mut messages = Vec::new();
        for row in rows {
            let (id, parent_id, child_ids, role, content, timestamp, sources_json) = row?;
            messages.push(Message {
                id,
                parent_id,
                child_ids: serde_json::from_str(&child_ids)?,
                role: match role.as_str() {
                    "user" => Role::User,
                    "assistant" => Role::Assistant,
                    _ => return Err(format!("unknown stored role: {role}").into()),
                },
                content,
                timestamp,
                sources: serde_json::from_str(&sources_json)?,
            });
        }
        Ok(Some(Conversation {
            id,
            title,
            current_id,
            messages,
        }))
    }

    pub fn map_remote(
        &mut self,
        conversation_id: &str,
        backend: &str,
        remote_id: &str,
    ) -> rusqlite::Result<()> {
        self.connection.execute(
            "INSERT INTO remote_mappings(conversation_id,backend,remote_id) VALUES (?1,?2,?3)
             ON CONFLICT(conversation_id,backend) DO UPDATE SET remote_id=excluded.remote_id",
            params![conversation_id, backend, remote_id],
        )?;
        Ok(())
    }

    pub fn remote_id(
        &self,
        conversation_id: &str,
        backend: &str,
    ) -> rusqlite::Result<Option<String>> {
        self.connection
            .query_row(
                "SELECT remote_id FROM remote_mappings WHERE conversation_id=?1 AND backend=?2",
                params![conversation_id, backend],
                |row| row.get(0),
            )
            .optional()
    }

    pub fn conversation_id_for_remote(
        &self,
        backend: &str,
        remote_id: &str,
    ) -> rusqlite::Result<Option<String>> {
        self.connection
            .query_row(
                "SELECT conversation_id FROM remote_mappings WHERE backend=?1 AND remote_id=?2",
                params![backend, remote_id],
                |row| row.get(0),
            )
            .optional()
    }

    pub fn map_message_remote(
        &mut self,
        conversation_id: &str,
        backend: &str,
        local_message_id: &str,
        remote_message_id: &str,
    ) -> rusqlite::Result<()> {
        self.connection.execute(
            "INSERT INTO message_remote_mappings(conversation_id,backend,local_message_id,remote_message_id)
             VALUES (?1,?2,?3,?4)
             ON CONFLICT(conversation_id,backend,local_message_id)
             DO UPDATE SET remote_message_id=excluded.remote_message_id",
            params![conversation_id, backend, local_message_id, remote_message_id],
        )?;
        Ok(())
    }

    pub fn local_message_id_for_remote(
        &self,
        conversation_id: &str,
        backend: &str,
        remote_message_id: &str,
    ) -> rusqlite::Result<Option<String>> {
        self.connection
            .query_row(
                "SELECT local_message_id FROM message_remote_mappings
                 WHERE conversation_id=?1 AND backend=?2 AND remote_message_id=?3",
                params![conversation_id, backend, remote_message_id],
                |row| row.get(0),
            )
            .optional()
    }

    pub fn remote_message_id_for_local(
        &self,
        conversation_id: &str,
        backend: &str,
        local_message_id: &str,
    ) -> rusqlite::Result<Option<String>> {
        self.connection
            .query_row(
                "SELECT remote_message_id FROM message_remote_mappings
                 WHERE conversation_id=?1 AND backend=?2 AND local_message_id=?3",
                params![conversation_id, backend, local_message_id],
                |row| row.get(0),
            )
            .optional()
    }
}
