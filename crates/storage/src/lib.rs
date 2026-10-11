use conversation_model::{
    ContentBlock, Conversation, ConversationId, Message, MessageId, MessageRole, SyncPolicy,
};
use omarchy_owui_secret_storage::CredentialId;
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use std::collections::BTreeMap;
use std::path::Path;
use thiserror::Error;
use uuid::Uuid;

mod sync_queue;
pub use sync_queue::{SyncObjectType, SyncOperation, SyncQueueItem, SyncQueueState};

#[derive(Debug, Error)]
pub enum StorageError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("invalid identifier in local database: {0}")]
    InvalidUuid(#[from] uuid::Error),
    #[error("remote chat {remote_chat_id} is already mapped to another local conversation for instance {instance_id}")]
    DuplicateRemoteMapping {
        instance_id: String,
        remote_chat_id: String,
    },
    #[error("invalid sync queue {field} stored in database: {value}")]
    InvalidSyncQueueValue { field: String, value: String },
    #[error("message {message_id} not found in conversation {conversation_id}")]
    MessageNotFound {
        conversation_id: ConversationId,
        message_id: MessageId,
    },
    #[error("conversation {0} not found")]
    ConversationNotFound(ConversationId),
    #[error("a Synced conversation must select an Open WebUI instance")]
    SyncedPolicyRequiresInstance,
    #[error("only Synced conversations can be added to the synchronization queue")]
    SyncPolicyDoesNotAllowUpload,
    #[error("sync queue backend does not match the conversation's selected instance")]
    SyncInstanceMismatch,
    #[error("invalid conversation sync policy stored in database: {0}")]
    InvalidSyncPolicy(String),
    #[error("invalid Open WebUI auth mode stored in database: {0}")]
    InvalidOpenWebUiAuthMode(String),
}

fn sync_policy_db_str(policy: SyncPolicy) -> &'static str {
    match policy {
        SyncPolicy::Synced => "synced",
        SyncPolicy::LocalOnly => "local_only",
        SyncPolicy::Temporary => "temporary",
    }
}

fn parse_sync_policy(value: &str) -> Result<SyncPolicy, StorageError> {
    match value {
        "synced" => Ok(SyncPolicy::Synced),
        "local_only" => Ok(SyncPolicy::LocalOnly),
        "temporary" => Ok(SyncPolicy::Temporary),
        other => Err(StorageError::InvalidSyncPolicy(other.into())),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConversationSummary {
    pub id: ConversationId,
    pub title: String,
    pub updated_at_ms: i64,
    pub sync_policy: SyncPolicy,
    pub sync_instance_id: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IncomingRemoteDeletion {
    pub backend: String,
    pub conversation_id: ConversationId,
    pub remote_chat_id: String,
    pub detected_at_ms: i64,
}

pub const INCOMING_REMOTE_DELETION_CONFLICT: &str =
    "Remote chat was deleted; restore or remove the local copy";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConversationSearchResult {
    pub conversation_id: ConversationId,
    pub title: String,
    pub updated_at_ms: i64,
    pub message_id: Option<MessageId>,
    pub excerpt: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderProfile {
    pub id: Uuid,
    pub name: String,
    pub base_url: String,
    pub default_model: Option<String>,
    pub credential_id: Option<CredentialId>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpenWebUiAuthMode {
    ApiKey,
    Password,
}

impl OpenWebUiAuthMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::ApiKey => "api_key",
            Self::Password => "password",
        }
    }

    fn parse(value: &str) -> Result<Self, StorageError> {
        match value {
            "api_key" => Ok(Self::ApiKey),
            "password" => Ok(Self::Password),
            other => Err(StorageError::InvalidOpenWebUiAuthMode(other.to_owned())),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpenWebUiInstance {
    pub id: Uuid,
    pub name: String,
    pub base_url: String,
    pub email: Option<String>,
    pub auth_mode: OpenWebUiAuthMode,
    pub credential_id: CredentialId,
    pub server_version: Option<String>,
    pub web_search: Option<bool>,
    pub websocket: Option<bool>,
    pub model_ids: Vec<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

pub struct SqliteRepository {
    connection: Connection,
}

impl SqliteRepository {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        Self::from_connection(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self, StorageError> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(mut connection: Connection) -> Result<Self, StorageError> {
        connection.pragma_update(None, "foreign_keys", "ON")?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS conversations (
                id TEXT PRIMARY KEY NOT NULL,
                title TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                active_message_id TEXT,
                remote_mappings_json TEXT NOT NULL,
                sync_policy TEXT NOT NULL DEFAULT 'local_only',
                sync_instance_id TEXT,
                FOREIGN KEY (id, active_message_id)
                    REFERENCES messages(conversation_id, message_id)
                    DEFERRABLE INITIALLY DEFERRED
            );
            CREATE TABLE IF NOT EXISTS messages (
                sequence INTEGER PRIMARY KEY AUTOINCREMENT,
                conversation_id TEXT NOT NULL,
                message_id TEXT NOT NULL,
                parent_message_id TEXT,
                role_json TEXT NOT NULL,
                timestamp_ms INTEGER NOT NULL,
                provider TEXT,
                model TEXT,
                content_blocks_json TEXT NOT NULL,
                metadata_json TEXT NOT NULL,
                remote_mappings_json TEXT NOT NULL DEFAULT '{}',
                UNIQUE (conversation_id, message_id),
                FOREIGN KEY (conversation_id)
                    REFERENCES conversations(id) ON DELETE CASCADE,
                FOREIGN KEY (conversation_id, parent_message_id)
                    REFERENCES messages(conversation_id, message_id)
                    DEFERRABLE INITIALLY DEFERRED
            );
            CREATE INDEX IF NOT EXISTS messages_by_conversation_sequence
                ON messages(conversation_id, sequence);
            CREATE INDEX IF NOT EXISTS conversations_by_updated
                ON conversations(updated_at_ms DESC);
            CREATE VIRTUAL TABLE IF NOT EXISTS conversation_title_search
                USING fts5(conversation_id UNINDEXED, title);
            CREATE VIRTUAL TABLE IF NOT EXISTS message_search
                USING fts5(conversation_id UNINDEXED, message_id UNINDEXED, body);
            CREATE TABLE IF NOT EXISTS composer_drafts (
                conversation_id TEXT PRIMARY KEY NOT NULL,
                text TEXT NOT NULL,
                FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE
            );
            CREATE TABLE IF NOT EXISTS local_schema_metadata (
                key TEXT PRIMARY KEY NOT NULL,
                value TEXT NOT NULL
            );
            CREATE TRIGGER IF NOT EXISTS conversations_search_ai AFTER INSERT ON conversations BEGIN
                INSERT INTO conversation_title_search(conversation_id, title)
                VALUES (new.id, new.title);
            END;
            CREATE TRIGGER IF NOT EXISTS conversations_search_au AFTER UPDATE OF title ON conversations BEGIN
                DELETE FROM conversation_title_search WHERE conversation_id = old.id;
                INSERT INTO conversation_title_search(conversation_id, title)
                VALUES (new.id, new.title);
            END;
            CREATE TRIGGER IF NOT EXISTS conversations_search_ad AFTER DELETE ON conversations BEGIN
                DELETE FROM conversation_title_search WHERE conversation_id = old.id;
            END;
            DROP TRIGGER IF EXISTS messages_search_ai;
            DROP TRIGGER IF EXISTS messages_search_au;
            DROP TRIGGER IF EXISTS messages_search_ad;
            CREATE TRIGGER IF NOT EXISTS messages_search_v2_ai AFTER INSERT ON messages BEGIN
                INSERT INTO message_search(conversation_id, message_id, body)
                VALUES (
                    new.conversation_id,
                    new.message_id,
                    COALESCE((
                        SELECT group_concat(CASE json_extract(block.value, '$.type')
                            WHEN 'text' THEN json_extract(block.value, '$.value')
                            WHEN 'reasoning' THEN json_extract(block.value, '$.value')
                            WHEN 'source' THEN printf('%s %s %s',
                                json_extract(block.value, '$.value.title'),
                                json_extract(block.value, '$.value.url'),
                                json_extract(block.value, '$.value.snippet'))
                            WHEN 'attachment' THEN printf('%s %s',
                                json_extract(block.value, '$.value.name'),
                                json_extract(block.value, '$.value.contents'))
                            ELSE '' END, ' ')
                        FROM json_each(new.content_blocks_json) AS block
                    ), '')
                );
            END;
            CREATE TRIGGER IF NOT EXISTS messages_search_v2_au AFTER UPDATE OF content_blocks_json ON messages BEGIN
                DELETE FROM message_search
                WHERE conversation_id = old.conversation_id AND message_id = old.message_id;
                INSERT INTO message_search(conversation_id, message_id, body)
                VALUES (
                    new.conversation_id,
                    new.message_id,
                    COALESCE((
                        SELECT group_concat(CASE json_extract(block.value, '$.type')
                            WHEN 'text' THEN json_extract(block.value, '$.value')
                            WHEN 'reasoning' THEN json_extract(block.value, '$.value')
                            WHEN 'source' THEN printf('%s %s %s',
                                json_extract(block.value, '$.value.title'),
                                json_extract(block.value, '$.value.url'),
                                json_extract(block.value, '$.value.snippet'))
                            WHEN 'attachment' THEN printf('%s %s',
                                json_extract(block.value, '$.value.name'),
                                json_extract(block.value, '$.value.contents'))
                            ELSE '' END, ' ')
                        FROM json_each(new.content_blocks_json) AS block
                    ), '')
                );
            END;
            CREATE TRIGGER IF NOT EXISTS messages_search_v2_ad AFTER DELETE ON messages BEGIN
                DELETE FROM message_search
                WHERE conversation_id = old.conversation_id AND message_id = old.message_id;
            END;
            CREATE TABLE IF NOT EXISTS provider_profiles (
                id TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL,
                base_url TEXT NOT NULL,
                default_model TEXT,
                credential_id TEXT,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS provider_profiles_by_updated
                ON provider_profiles(updated_at_ms DESC);
            CREATE TABLE IF NOT EXISTS openwebui_instances (
                id TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL,
                base_url TEXT NOT NULL,
                email TEXT,
                auth_mode TEXT NOT NULL,
                credential_id TEXT NOT NULL,
                server_version TEXT,
                web_search INTEGER,
                websocket INTEGER,
                model_ids_json TEXT NOT NULL DEFAULT '[]',
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS openwebui_instances_by_updated
                ON openwebui_instances(updated_at_ms DESC);
            CREATE TABLE IF NOT EXISTS sync_queue (
                id TEXT PRIMARY KEY NOT NULL,
                backend TEXT NOT NULL,
                object_type TEXT NOT NULL,
                object_id TEXT NOT NULL,
                operation TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                attempt_count INTEGER NOT NULL DEFAULT 0,
                next_attempt_at_ms INTEGER NOT NULL,
                last_error TEXT,
                state TEXT NOT NULL,
                generation INTEGER NOT NULL DEFAULT 1,
                lease_until_ms INTEGER,
                remote_create_started INTEGER NOT NULL DEFAULT 0,
                UNIQUE (backend, object_type, object_id, operation)
            );
            CREATE TABLE IF NOT EXISTS sync_bases (
                backend TEXT NOT NULL,
                conversation_id TEXT NOT NULL,
                snapshot_json TEXT NOT NULL,
                observed_at_ms INTEGER NOT NULL,
                PRIMARY KEY (backend, conversation_id)
            );
            CREATE TABLE IF NOT EXISTS incoming_remote_deletions (
                backend TEXT NOT NULL,
                conversation_id TEXT NOT NULL,
                remote_chat_id TEXT NOT NULL,
                detected_at_ms INTEGER NOT NULL,
                PRIMARY KEY (backend, conversation_id),
                FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE
            );
            CREATE INDEX IF NOT EXISTS sync_queue_due
                ON sync_queue(backend, state, next_attempt_at_ms, created_at_ms);
            CREATE INDEX IF NOT EXISTS sync_queue_by_object
                ON sync_queue(backend, object_type, object_id);",
        )?;
        sync_queue::migrate_legacy_remote_creates(&mut connection)?;
        let has_remote_mappings = {
            let mut statement = connection.prepare("PRAGMA table_info(messages)")?;
            let columns = statement
                .query_map([], |row| row.get::<_, String>(1))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            columns
                .iter()
                .any(|column| column == "remote_mappings_json")
        };
        if !has_remote_mappings {
            connection.execute(
                "ALTER TABLE messages ADD COLUMN remote_mappings_json TEXT NOT NULL DEFAULT '{}'",
                [],
            )?;
        }
        let conversation_columns = {
            let mut statement = connection.prepare("PRAGMA table_info(conversations)")?;
            let rows = statement.query_map([], |row| row.get::<_, String>(1))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if !conversation_columns
            .iter()
            .any(|column| column == "sync_policy")
        {
            connection.execute(
                "ALTER TABLE conversations ADD COLUMN sync_policy TEXT NOT NULL DEFAULT 'local_only'",
                [],
            )?;
        }
        if !conversation_columns
            .iter()
            .any(|column| column == "sync_instance_id")
        {
            connection.execute(
                "ALTER TABLE conversations ADD COLUMN sync_instance_id TEXT",
                [],
            )?;
        }
        let search_index_version: Option<String> = connection
            .query_row(
                "SELECT value FROM local_schema_metadata WHERE key = 'search_index_version'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if search_index_version.as_deref() != Some("2") {
            connection.execute_batch(
                "BEGIN IMMEDIATE;
                DELETE FROM conversation_title_search;
                DELETE FROM message_search;
                INSERT INTO conversation_title_search(conversation_id, title)
                    SELECT id, title FROM conversations;
                INSERT INTO message_search(conversation_id, message_id, body)
                    SELECT m.conversation_id, m.message_id,
                        COALESCE((
                            SELECT group_concat(CASE json_extract(block.value, '$.type')
                                WHEN 'text' THEN json_extract(block.value, '$.value')
                                WHEN 'reasoning' THEN json_extract(block.value, '$.value')
                                WHEN 'source' THEN printf('%s %s %s',
                                    json_extract(block.value, '$.value.title'),
                                    json_extract(block.value, '$.value.url'),
                                    json_extract(block.value, '$.value.snippet'))
                                WHEN 'attachment' THEN printf('%s %s',
                                    json_extract(block.value, '$.value.name'),
                                    json_extract(block.value, '$.value.contents'))
                                ELSE '' END, ' ')
                            FROM json_each(m.content_blocks_json) AS block
                        ), '')
                    FROM messages m;
                INSERT OR REPLACE INTO local_schema_metadata(key, value)
                    VALUES ('search_index_version', '2');
                COMMIT;",
            )?;
        }
        Ok(Self { connection })
    }

    pub fn save_conversation(&mut self, conversation: &Conversation) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        save_conversation_in_transaction(&transaction, conversation)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn save_composer_draft(
        &mut self,
        id: ConversationId,
        text: &str,
    ) -> Result<(), StorageError> {
        self.connection.execute(
            "INSERT INTO composer_drafts (conversation_id, text) VALUES (?1, ?2)
             ON CONFLICT(conversation_id) DO UPDATE SET text = excluded.text",
            params![id.to_string(), text],
        )?;
        Ok(())
    }

    pub fn load_composer_draft(&self, id: ConversationId) -> Result<Option<String>, StorageError> {
        Ok(self
            .connection
            .query_row(
                "SELECT text FROM composer_drafts WHERE conversation_id = ?1",
                params![id.to_string()],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn clear_composer_draft(&mut self, id: ConversationId) -> Result<(), StorageError> {
        self.connection.execute(
            "DELETE FROM composer_drafts WHERE conversation_id = ?1",
            params![id.to_string()],
        )?;
        Ok(())
    }

    pub fn update_conversation_title(
        &mut self,
        conversation_id: ConversationId,
        title: &str,
    ) -> Result<bool, StorageError> {
        let changed = self.connection.execute(
            "UPDATE conversations SET title = ?1 WHERE id = ?2",
            params![title, conversation_id.to_string()],
        )?;
        Ok(changed > 0)
    }

    pub fn update_conversation_title_if_current(
        &mut self,
        conversation_id: ConversationId,
        expected_title: &str,
        title: &str,
    ) -> Result<bool, StorageError> {
        let changed = self.connection.execute(
            "UPDATE conversations SET title = ?1 WHERE id = ?2 AND title = ?3",
            params![title, conversation_id.to_string(), expected_title],
        )?;
        Ok(changed > 0)
    }

    pub fn update_conversation_title_and_sync_base_if_current(
        &mut self,
        conversation_id: ConversationId,
        backend: &str,
        expected_title: &str,
        title: &str,
        expected_base: (&str, i64),
        replacement_base: (&str, i64),
    ) -> Result<bool, StorageError> {
        let (expected_base_json, expected_observed_at_ms) = expected_base;
        let (snapshot_json, observed_at_ms) = replacement_base;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let is_deleted = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM incoming_remote_deletions
             WHERE backend = ?1 AND conversation_id = ?2)",
            params![backend, conversation_id.to_string()],
            |row| row.get::<_, bool>(0),
        )?;
        if is_deleted {
            transaction.rollback()?;
            return Ok(false);
        }
        let title_changed = transaction.execute(
            "UPDATE conversations SET title = ?1 WHERE id = ?2 AND title = ?3",
            params![title, conversation_id.to_string(), expected_title],
        )?;
        if title_changed != 1 {
            transaction.rollback()?;
            return Ok(false);
        }
        let base_changed = transaction.execute(
            "UPDATE sync_bases SET snapshot_json = ?1, observed_at_ms = ?2
             WHERE backend = ?3 AND conversation_id = ?4
                AND snapshot_json = ?5 AND observed_at_ms = ?6",
            params![
                snapshot_json,
                observed_at_ms,
                backend,
                conversation_id.to_string(),
                expected_base_json,
                expected_observed_at_ms,
            ],
        )?;
        if base_changed != 1 {
            transaction.rollback()?;
            return Ok(false);
        }
        transaction.commit()?;
        Ok(true)
    }

    pub fn delete_conversation(&mut self, id: ConversationId) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        let id_text = id.to_string();
        transaction.execute(
            "DELETE FROM sync_queue WHERE object_type = 'conversation' AND object_id = ?1",
            params![id_text],
        )?;
        transaction.execute(
            "DELETE FROM sync_bases WHERE conversation_id = ?1",
            params![id_text],
        )?;
        transaction.execute(
            "DELETE FROM incoming_remote_deletions WHERE conversation_id = ?1",
            params![id_text],
        )?;
        transaction.execute("DELETE FROM conversations WHERE id = ?1", params![id_text])?;
        transaction.commit()?;
        Ok(())
    }

    pub fn record_incoming_remote_deletion(
        &mut self,
        backend: &str,
        conversation_id: ConversationId,
        remote_chat_id: &str,
        detected_at_ms: i64,
    ) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO incoming_remote_deletions
                (backend, conversation_id, remote_chat_id, detected_at_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (backend, conversation_id) DO UPDATE SET
                remote_chat_id = excluded.remote_chat_id,
                detected_at_ms = excluded.detected_at_ms",
            params![
                backend,
                conversation_id.to_string(),
                remote_chat_id,
                detected_at_ms
            ],
        )?;
        transaction.execute(
            "UPDATE sync_queue SET state = 'conflict',
                last_error = ?3,
                generation = generation + 1, lease_until_ms = NULL
             WHERE backend = ?1 AND object_type = 'conversation' AND object_id = ?2
                AND operation = 'upsert' AND state IN ('pending', 'processing')",
            params![
                backend,
                conversation_id.to_string(),
                INCOMING_REMOTE_DELETION_CONFLICT
            ],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn load_incoming_remote_deletion(
        &self,
        backend: &str,
        conversation_id: ConversationId,
    ) -> Result<Option<IncomingRemoteDeletion>, StorageError> {
        self.connection
            .query_row(
                "SELECT backend, conversation_id, remote_chat_id, detected_at_ms
                 FROM incoming_remote_deletions WHERE backend = ?1 AND conversation_id = ?2",
                params![backend, conversation_id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?
            .map(|(backend, id, remote_chat_id, detected_at_ms)| {
                Ok::<_, StorageError>(IncomingRemoteDeletion {
                    backend,
                    conversation_id: ConversationId(Uuid::parse_str(&id)?),
                    remote_chat_id,
                    detected_at_ms,
                })
            })
            .transpose()
    }

    pub fn clear_incoming_remote_deletion(
        &mut self,
        backend: &str,
        conversation_id: ConversationId,
    ) -> Result<bool, StorageError> {
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute(
            "DELETE FROM incoming_remote_deletions WHERE backend = ?1 AND conversation_id = ?2",
            params![backend, conversation_id.to_string()],
        )?;
        if changed > 0 {
            transaction.execute(
                "UPDATE sync_queue SET state = 'pending', attempt_count = 0,
                    last_error = NULL, generation = generation + 1, lease_until_ms = NULL
                 WHERE backend = ?1 AND object_type = 'conversation' AND object_id = ?2
                    AND operation = 'upsert' AND state = 'conflict'
                    AND last_error = ?3",
                params![
                    backend,
                    conversation_id.to_string(),
                    INCOMING_REMOTE_DELETION_CONFLICT
                ],
            )?;
        }
        transaction.commit()?;
        Ok(changed > 0)
    }

    pub fn restore_remote_deleted_conversation(
        &mut self,
        conversation: &Conversation,
        backend: &str,
    ) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        save_conversation_in_transaction(&transaction, conversation)?;
        let conversation_id = conversation.id.to_string();
        transaction.execute(
            "DELETE FROM sync_queue WHERE backend = ?1 AND object_type = 'conversation'
                AND object_id = ?2 AND operation = 'upsert'",
            params![backend, conversation_id],
        )?;
        transaction.execute(
            "DELETE FROM sync_bases WHERE backend = ?1 AND conversation_id = ?2",
            params![backend, conversation_id],
        )?;
        transaction.execute(
            "DELETE FROM incoming_remote_deletions WHERE backend = ?1 AND conversation_id = ?2",
            params![backend, conversation_id],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn save_sync_base(
        &mut self,
        backend: &str,
        conversation_id: ConversationId,
        snapshot_json: &str,
        observed_at_ms: i64,
    ) -> Result<(), StorageError> {
        self.connection.execute(
            "INSERT INTO sync_bases (backend, conversation_id, snapshot_json, observed_at_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (backend, conversation_id) DO UPDATE SET
                snapshot_json = excluded.snapshot_json,
                observed_at_ms = excluded.observed_at_ms",
            params![
                backend,
                conversation_id.to_string(),
                snapshot_json,
                observed_at_ms
            ],
        )?;
        Ok(())
    }

    pub fn save_conversation_and_sync_base_if_not_deleted(
        &mut self,
        conversation: &Conversation,
        backend: &str,
        snapshot_json: &str,
        observed_at_ms: i64,
    ) -> Result<bool, StorageError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let is_deleted = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM incoming_remote_deletions
             WHERE backend = ?1 AND conversation_id = ?2)",
            params![backend, conversation.id.to_string()],
            |row| row.get::<_, bool>(0),
        )?;
        if is_deleted {
            transaction.commit()?;
            return Ok(false);
        }
        save_conversation_in_transaction(&transaction, conversation)?;
        transaction.execute(
            "INSERT INTO sync_bases (backend, conversation_id, snapshot_json, observed_at_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (backend, conversation_id) DO UPDATE SET
                snapshot_json = excluded.snapshot_json,
                observed_at_ms = excluded.observed_at_ms",
            params![
                backend,
                conversation.id.to_string(),
                snapshot_json,
                observed_at_ms
            ],
        )?;
        transaction.commit()?;
        Ok(true)
    }

    pub fn load_sync_base(
        &self,
        backend: &str,
        conversation_id: ConversationId,
    ) -> Result<Option<(String, i64)>, StorageError> {
        Ok(self
            .connection
            .query_row(
                "SELECT snapshot_json, observed_at_ms FROM sync_bases
                 WHERE backend = ?1 AND conversation_id = ?2",
                params![backend, conversation_id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    pub fn load_conversation(
        &self,
        id: ConversationId,
    ) -> Result<Option<Conversation>, StorageError> {
        let id_text = id.to_string();
        let header = self
            .connection
            .query_row(
                "SELECT title, created_at_ms, updated_at_ms,
                        active_message_id, remote_mappings_json, sync_policy, sync_instance_id
                 FROM conversations WHERE id = ?1",
                [&id_text],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, Option<String>>(6)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            title,
            created_at_ms,
            updated_at_ms,
            active_id,
            mappings_json,
            sync_policy,
            sync_instance_id,
        )) = header
        else {
            return Ok(None);
        };

        let remote_mappings = serde_json::from_str::<BTreeMap<String, String>>(&mappings_json)?;
        let records = {
            let mut statement = self.connection.prepare(
                "SELECT message_id, parent_message_id, role_json, timestamp_ms,
                        provider, model, content_blocks_json, metadata_json, remote_mappings_json
                 FROM messages WHERE conversation_id = ?1 ORDER BY sequence",
            )?;
            let rows = statement.query_map([&id_text], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut messages = Vec::with_capacity(records.len());
        for (
            message_id,
            parent_id,
            role_json,
            timestamp_ms,
            provider,
            model,
            blocks_json,
            metadata_json,
            remote_mappings_json,
        ) in records
        {
            messages.push(Message {
                id: MessageId(Uuid::parse_str(&message_id)?),
                parent_id: parent_id
                    .map(|parent_id| Uuid::parse_str(&parent_id).map(MessageId))
                    .transpose()?,
                role: serde_json::from_str::<MessageRole>(&role_json)?,
                timestamp_ms,
                provider,
                model,
                content_blocks: serde_json::from_str::<Vec<ContentBlock>>(&blocks_json)?,
                metadata: serde_json::from_str(&metadata_json)?,
                remote_mappings: serde_json::from_str(&remote_mappings_json)?,
            });
        }

        Ok(Some(Conversation {
            id,
            title,
            created_at_ms,
            updated_at_ms,
            active_message_id: active_id
                .map(|active_id| Uuid::parse_str(&active_id).map(MessageId))
                .transpose()?,
            messages,
            remote_mappings,
            sync_policy: parse_sync_policy(&sync_policy)?,
            sync_instance_id,
        }))
    }

    pub fn load_conversation_by_remote_mapping(
        &self,
        instance_id: &str,
        remote_chat_id: &str,
    ) -> Result<Option<Conversation>, StorageError> {
        let mappings = {
            let mut statement = self
                .connection
                .prepare("SELECT id, remote_mappings_json FROM conversations")?;
            let rows = statement.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (conversation_id, mappings_json) in mappings {
            let mappings = serde_json::from_str::<BTreeMap<String, String>>(&mappings_json)?;
            if mappings
                .get(instance_id)
                .is_some_and(|mapped_id| mapped_id == remote_chat_id)
            {
                return self.load_conversation(ConversationId(Uuid::parse_str(&conversation_id)?));
            }
        }
        Ok(None)
    }

    pub fn update_message_content(
        &mut self,
        conversation_id: ConversationId,
        message_id: MessageId,
        content_blocks: Vec<ContentBlock>,
        updated_at_ms: i64,
    ) -> Result<(), StorageError> {
        self.update_message_content_internal(
            conversation_id,
            message_id,
            content_blocks,
            None,
            updated_at_ms,
        )
    }

    pub fn update_message_content_with_timestamp(
        &mut self,
        conversation_id: ConversationId,
        message_id: MessageId,
        content_blocks: Vec<ContentBlock>,
        message_timestamp_ms: i64,
        updated_at_ms: i64,
    ) -> Result<(), StorageError> {
        self.update_message_content_internal(
            conversation_id,
            message_id,
            content_blocks,
            Some(message_timestamp_ms),
            updated_at_ms,
        )
    }

    fn update_message_content_internal(
        &mut self,
        conversation_id: ConversationId,
        message_id: MessageId,
        content_blocks: Vec<ContentBlock>,
        message_timestamp_ms: Option<i64>,
        updated_at_ms: i64,
    ) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        let content_blocks_json = serde_json::to_string(&content_blocks)?;
        let conversation_id_text = conversation_id.to_string();
        let message_id_text = message_id.to_string();
        let updated = if let Some(message_timestamp_ms) = message_timestamp_ms {
            transaction.execute(
                "UPDATE messages SET content_blocks_json = ?1, timestamp_ms = ?2
                 WHERE conversation_id = ?3 AND message_id = ?4",
                params![
                    content_blocks_json,
                    message_timestamp_ms,
                    conversation_id_text,
                    message_id_text
                ],
            )?
        } else {
            transaction.execute(
                "UPDATE messages SET content_blocks_json = ?1
                 WHERE conversation_id = ?2 AND message_id = ?3",
                params![content_blocks_json, conversation_id_text, message_id_text],
            )?
        };
        if updated == 0 {
            return Err(StorageError::MessageNotFound {
                conversation_id,
                message_id,
            });
        }
        transaction.execute(
            "UPDATE conversations
             SET updated_at_ms = MAX(updated_at_ms, ?1)
             WHERE id = ?2",
            params![updated_at_ms, conversation_id_text],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn list_conversations(
        &self,
        limit: usize,
    ) -> Result<Vec<ConversationSummary>, StorageError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let records = {
            let mut statement = self.connection.prepare(
                "SELECT id, title, updated_at_ms, sync_policy, sync_instance_id
                 FROM conversations
                 ORDER BY updated_at_ms DESC, id DESC
                 LIMIT ?1",
            )?;
            let rows = statement.query_map([limit], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        records
            .into_iter()
            .map(
                |(id, title, updated_at_ms, sync_policy, sync_instance_id)| {
                    Ok(ConversationSummary {
                        id: ConversationId(Uuid::parse_str(&id)?),
                        title,
                        updated_at_ms,
                        sync_policy: parse_sync_policy(&sync_policy)?,
                        sync_instance_id,
                    })
                },
            )
            .collect()
    }

    pub fn list_conversations_excluding(
        &mut self,
        limit: usize,
        excluded_ids: &[ConversationId],
    ) -> Result<Vec<ConversationSummary>, StorageError> {
        self.connection.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS history_page_excluded (
                conversation_id TEXT PRIMARY KEY NOT NULL
            );
            DELETE FROM history_page_excluded;",
        )?;
        {
            let mut statement = self.connection.prepare(
                "INSERT OR IGNORE INTO history_page_excluded(conversation_id) VALUES (?1)",
            )?;
            for id in excluded_ids {
                statement.execute([id.to_string()])?;
            }
        }

        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut statement = self.connection.prepare(
            "SELECT id, title, updated_at_ms, sync_policy, sync_instance_id
             FROM conversations
             WHERE NOT EXISTS (
                 SELECT 1 FROM history_page_excluded AS excluded
                 WHERE excluded.conversation_id = conversations.id
             )
             ORDER BY updated_at_ms DESC, id DESC
             LIMIT ?1",
        )?;
        let rows = statement.query_map([limit], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        })?;
        rows.map(|row| {
            let (id, title, updated_at_ms, sync_policy, sync_instance_id) = row?;
            Ok(ConversationSummary {
                id: ConversationId(Uuid::parse_str(&id)?),
                title,
                updated_at_ms,
                sync_policy: parse_sync_policy(&sync_policy)?,
                sync_instance_id,
            })
        })
        .collect()
    }

    pub fn list_synced_conversation_ids_for_instance(
        &self,
        backend: &str,
    ) -> Result<Vec<ConversationId>, StorageError> {
        let mut statement = self.connection.prepare(
            "SELECT id FROM conversations
             WHERE sync_policy = 'synced' AND sync_instance_id = ?1
             ORDER BY updated_at_ms DESC, id DESC",
        )?;
        let rows = statement.query_map([backend], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(ConversationId(Uuid::parse_str(&row?)?)))
            .collect()
    }

    pub fn search_conversations(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<ConversationSearchResult>, StorageError> {
        let terms = query
            .split_whitespace()
            .map(|term| format!("\"{}\"", term.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" AND ");
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut statement = self.connection.prepare(
            "SELECT conversation_id, title, updated_at_ms, message_id, excerpt
             FROM (
                 SELECT c.id AS conversation_id, c.title, c.updated_at_ms,
                        NULL AS message_id,
                        snippet(conversation_title_search, 1, '', '', '…', 12) AS excerpt
                 FROM conversation_title_search
                 JOIN conversations c ON c.id = conversation_title_search.conversation_id
                 WHERE conversation_title_search MATCH ?1
                 UNION ALL
                 SELECT c.id AS conversation_id, c.title, c.updated_at_ms,
                        message_search.message_id,
                        snippet(message_search, 2, '', '', '…', 12) AS excerpt
                 FROM message_search
                 JOIN conversations c ON c.id = message_search.conversation_id
                 WHERE message_search MATCH ?1
             )
             ORDER BY updated_at_ms DESC, conversation_id
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![terms, limit], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        rows.map(|row| {
            let (conversation_id, title, updated_at_ms, message_id, excerpt) = row?;
            Ok(ConversationSearchResult {
                conversation_id: ConversationId(Uuid::parse_str(&conversation_id)?),
                title,
                updated_at_ms,
                message_id: message_id
                    .map(|message_id| Uuid::parse_str(&message_id).map(MessageId))
                    .transpose()?,
                excerpt,
            })
        })
        .collect()
    }

    pub fn save_provider_profile(&mut self, profile: &ProviderProfile) -> Result<(), StorageError> {
        self.connection.execute(
            "INSERT INTO provider_profiles (
                id, name, base_url, default_model, credential_id,
                created_at_ms, updated_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                base_url = excluded.base_url,
                default_model = excluded.default_model,
                credential_id = excluded.credential_id,
                updated_at_ms = excluded.updated_at_ms",
            params![
                profile.id.to_string(),
                profile.name,
                profile.base_url,
                profile.default_model,
                profile.credential_id.map(|id| id.to_string()),
                profile.created_at_ms,
                profile.updated_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn load_provider_profile(&self, id: Uuid) -> Result<Option<ProviderProfile>, StorageError> {
        let record = self
            .connection
            .query_row(
                "SELECT name, base_url, default_model, credential_id,
                        created_at_ms, updated_at_ms
                 FROM provider_profiles WHERE id = ?1",
                [id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((name, base_url, default_model, credential_id, created_at_ms, updated_at_ms)) =
            record
        else {
            return Ok(None);
        };

        Ok(Some(ProviderProfile {
            id,
            name,
            base_url,
            default_model,
            credential_id: credential_id
                .map(|credential_id| Uuid::parse_str(&credential_id).map(CredentialId))
                .transpose()?,
            created_at_ms,
            updated_at_ms,
        }))
    }

    pub fn list_provider_profiles(&self) -> Result<Vec<ProviderProfile>, StorageError> {
        let records = {
            let mut statement = self.connection.prepare(
                "SELECT id, name, base_url, default_model, credential_id,
                        created_at_ms, updated_at_ms
                 FROM provider_profiles
                 ORDER BY updated_at_ms DESC, id DESC",
            )?;
            let rows = statement.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        records
            .into_iter()
            .map(
                |(
                    id,
                    name,
                    base_url,
                    default_model,
                    credential_id,
                    created_at_ms,
                    updated_at_ms,
                )| {
                    Ok(ProviderProfile {
                        id: Uuid::parse_str(&id)?,
                        name,
                        base_url,
                        default_model,
                        credential_id: credential_id
                            .map(|credential_id| Uuid::parse_str(&credential_id).map(CredentialId))
                            .transpose()?,
                        created_at_ms,
                        updated_at_ms,
                    })
                },
            )
            .collect()
    }

    pub fn save_openwebui_instance(
        &mut self,
        instance: &OpenWebUiInstance,
    ) -> Result<(), StorageError> {
        let model_ids_json = serde_json::to_string(&instance.model_ids)?;
        self.connection.execute(
            "INSERT INTO openwebui_instances (
                id, name, base_url, email, auth_mode, credential_id,
                server_version, web_search, websocket, model_ids_json,
                created_at_ms, updated_at_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                base_url = excluded.base_url,
                email = excluded.email,
                auth_mode = excluded.auth_mode,
                credential_id = excluded.credential_id,
                server_version = excluded.server_version,
                web_search = excluded.web_search,
                websocket = excluded.websocket,
                model_ids_json = excluded.model_ids_json,
                updated_at_ms = excluded.updated_at_ms",
            params![
                instance.id.to_string(),
                instance.name,
                instance.base_url,
                instance.email,
                instance.auth_mode.as_str(),
                instance.credential_id.to_string(),
                instance.server_version,
                instance.web_search,
                instance.websocket,
                model_ids_json,
                instance.created_at_ms,
                instance.updated_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn load_openwebui_instance(
        &self,
        id: Uuid,
    ) -> Result<Option<OpenWebUiInstance>, StorageError> {
        let record = self
            .connection
            .query_row(
                "SELECT name, base_url, email, auth_mode, credential_id,
                        server_version, web_search, websocket, model_ids_json,
                        created_at_ms, updated_at_ms
                 FROM openwebui_instances WHERE id = ?1",
                [id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, Option<bool>>(6)?,
                        row.get::<_, Option<bool>>(7)?,
                        row.get::<_, String>(8)?,
                        row.get::<_, i64>(9)?,
                        row.get::<_, i64>(10)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            name,
            base_url,
            email,
            auth_mode,
            credential_id,
            server_version,
            web_search,
            websocket,
            model_ids_json,
            created_at_ms,
            updated_at_ms,
        )) = record
        else {
            return Ok(None);
        };

        Ok(Some(OpenWebUiInstance {
            id,
            name,
            base_url,
            email,
            auth_mode: OpenWebUiAuthMode::parse(&auth_mode)?,
            credential_id: CredentialId(Uuid::parse_str(&credential_id)?),
            server_version,
            web_search,
            websocket,
            model_ids: serde_json::from_str(&model_ids_json)?,
            created_at_ms,
            updated_at_ms,
        }))
    }

    pub fn list_openwebui_instances(&self) -> Result<Vec<OpenWebUiInstance>, StorageError> {
        let ids = {
            let mut statement = self.connection.prepare(
                "SELECT id FROM openwebui_instances ORDER BY updated_at_ms DESC, id DESC",
            )?;
            let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut instances = Vec::with_capacity(ids.len());
        for id in ids {
            let id = Uuid::parse_str(&id)?;
            if let Some(instance) = self.load_openwebui_instance(id)? {
                instances.push(instance);
            }
        }
        Ok(instances)
    }
}

fn save_conversation_in_transaction(
    transaction: &Transaction<'_>,
    conversation: &Conversation,
) -> Result<(), StorageError> {
    if conversation.sync_policy == SyncPolicy::Synced && conversation.sync_instance_id.is_none() {
        return Err(StorageError::SyncedPolicyRequiresInstance);
    }
    let id = conversation.id.to_string();
    let active_message_id = conversation.active_message_id.map(|id| id.to_string());
    let remote_mappings = serde_json::to_string(&conversation.remote_mappings)?;
    let existing_mappings = {
        let mut statement = transaction
            .prepare("SELECT id, remote_mappings_json FROM conversations WHERE id <> ?1")?;
        let rows = statement.query_map([&id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (_, mappings_json) in existing_mappings {
        let existing = serde_json::from_str::<BTreeMap<String, String>>(&mappings_json)?;
        for (instance_id, remote_chat_id) in &conversation.remote_mappings {
            if existing.get(instance_id) == Some(remote_chat_id) {
                return Err(StorageError::DuplicateRemoteMapping {
                    instance_id: instance_id.clone(),
                    remote_chat_id: remote_chat_id.clone(),
                });
            }
        }
    }

    transaction.execute(
        "INSERT INTO conversations (
            id, title, created_at_ms, updated_at_ms,
            active_message_id, remote_mappings_json, sync_policy, sync_instance_id
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
        ON CONFLICT(id) DO UPDATE SET
            title = excluded.title,
            updated_at_ms = excluded.updated_at_ms,
            active_message_id = excluded.active_message_id,
            remote_mappings_json = excluded.remote_mappings_json,
            sync_policy = excluded.sync_policy,
            sync_instance_id = excluded.sync_instance_id",
        params![
            id,
            conversation.title,
            conversation.created_at_ms,
            conversation.updated_at_ms,
            active_message_id,
            remote_mappings,
            sync_policy_db_str(conversation.sync_policy),
            conversation.sync_instance_id.clone(),
        ],
    )?;

    for message in &conversation.messages {
        save_message(transaction, &id, message)?;
    }
    Ok(())
}

fn save_message(
    transaction: &Transaction<'_>,
    conversation_id: &str,
    message: &Message,
) -> Result<(), StorageError> {
    let role_json = serde_json::to_string(&message.role)?;
    let content_blocks_json = serde_json::to_string(&message.content_blocks)?;
    let metadata_json = serde_json::to_string(&message.metadata)?;
    let remote_mappings_json = serde_json::to_string(&message.remote_mappings)?;

    transaction.execute(
        "INSERT INTO messages (
            conversation_id, message_id, parent_message_id, role_json,
            timestamp_ms, provider, model, content_blocks_json, metadata_json, remote_mappings_json
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
        ON CONFLICT(conversation_id, message_id) DO UPDATE SET
            parent_message_id = excluded.parent_message_id,
            role_json = excluded.role_json,
            timestamp_ms = excluded.timestamp_ms,
            provider = excluded.provider,
            model = excluded.model,
            content_blocks_json = excluded.content_blocks_json,
            metadata_json = excluded.metadata_json,
            remote_mappings_json = excluded.remote_mappings_json",
        params![
            conversation_id,
            message.id.to_string(),
            message.parent_id.map(|id| id.to_string()),
            role_json,
            message.timestamp_ms,
            message.provider,
            message.model,
            content_blocks_json,
            metadata_json,
            remote_mappings_json,
        ],
    )?;
    Ok(())
}
