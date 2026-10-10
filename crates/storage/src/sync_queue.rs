use super::{
    save_conversation_in_transaction, SqliteRepository, StorageError,
    INCOMING_REMOTE_DELETION_CONFLICT,
};
use conversation_model::{ContentBlock, Conversation, ConversationId, MessageId, SyncPolicy};
use rusqlite::{params, OptionalExtension, Transaction};
use uuid::Uuid;

// The column and classification are one migration: never expose default-zero legacy
// rows if classification fails. Re-check under the write lock for concurrent opens.
pub(super) fn migrate_legacy_remote_creates(
    connection: &mut rusqlite::Connection,
) -> Result<(), StorageError> {
    let transaction =
        connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let has_marker = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('sync_queue')
         WHERE name = 'remote_create_started')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    if !has_marker {
        transaction.execute(
            "ALTER TABLE sync_queue ADD COLUMN remote_create_started INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
        let candidates = {
            let mut statement = transaction.prepare(
                "SELECT q.id, q.backend, c.remote_mappings_json
                 FROM sync_queue q LEFT JOIN conversations c ON c.id = q.object_id
                 WHERE q.object_type = 'conversation' AND q.operation = 'upsert'",
            )?;
            let rows = statement.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (id, backend, mappings_json) in candidates {
            // Match canonical mapping semantics (literal backend key, string values).
            // Malformed mappings abort/roll back rather than guessing remote identity.
            let mappings = mappings_json
                .map(|json| {
                    serde_json::from_str::<std::collections::BTreeMap<String, String>>(&json)
                })
                .transpose()?
                .unwrap_or_default();
            if !mappings.contains_key(&backend) {
                transaction.execute(
                    "UPDATE sync_queue SET remote_create_started = 1, state = 'conflict',
                        last_error = ?2, generation = generation + 1, lease_until_ms = NULL
                     WHERE id = ?1",
                    params![
                        id,
                        "Legacy remote chat creation outcome is unknown; check Open WebUI before explicitly resolving"
                    ],
                )?;
            }
        }
    }
    transaction.commit()?;
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncObjectType {
    Conversation,
    Message,
}

impl SyncObjectType {
    fn as_str(self) -> &'static str {
        match self {
            Self::Conversation => "conversation",
            Self::Message => "message",
        }
    }

    fn parse(value: &str) -> Result<Self, StorageError> {
        match value {
            "conversation" => Ok(Self::Conversation),
            "message" => Ok(Self::Message),
            other => Err(StorageError::InvalidSyncQueueValue {
                field: "object_type".into(),
                value: other.into(),
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncOperation {
    Upsert,
    Delete,
}

impl SyncOperation {
    fn as_str(self) -> &'static str {
        match self {
            Self::Upsert => "upsert",
            Self::Delete => "delete",
        }
    }

    fn parse(value: &str) -> Result<Self, StorageError> {
        match value {
            "upsert" => Ok(Self::Upsert),
            "delete" => Ok(Self::Delete),
            other => Err(StorageError::InvalidSyncQueueValue {
                field: "operation".into(),
                value: other.into(),
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncQueueState {
    Pending,
    Processing,
    Completed,
    Conflict,
    Error,
}

impl SyncQueueState {
    fn parse(value: &str) -> Result<Self, StorageError> {
        match value {
            "pending" => Ok(Self::Pending),
            "processing" => Ok(Self::Processing),
            "completed" => Ok(Self::Completed),
            "conflict" => Ok(Self::Conflict),
            "error" => Ok(Self::Error),
            other => Err(StorageError::InvalidSyncQueueValue {
                field: "state".into(),
                value: other.into(),
            }),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyncQueueItem {
    pub id: Uuid,
    pub backend: String,
    pub object_type: SyncObjectType,
    pub object_id: String,
    pub operation: SyncOperation,
    pub created_at_ms: i64,
    pub attempt_count: i64,
    pub next_attempt_at_ms: i64,
    pub last_error: Option<String>,
    pub state: SyncQueueState,
    pub generation: i64,
    pub lease_until_ms: Option<i64>,
}

type RawSyncQueueItem = (
    String,
    String,
    String,
    String,
    String,
    i64,
    i64,
    i64,
    Option<String>,
    String,
    i64,
    Option<i64>,
);

const SELECT_ITEM: &str = "SELECT id, backend, object_type, object_id, operation,
    created_at_ms, attempt_count, next_attempt_at_ms, last_error, state,
    generation, lease_until_ms FROM sync_queue";

fn parse_item(raw: RawSyncQueueItem) -> Result<SyncQueueItem, StorageError> {
    Ok(SyncQueueItem {
        id: Uuid::parse_str(&raw.0)?,
        backend: raw.1,
        object_type: SyncObjectType::parse(&raw.2)?,
        object_id: raw.3,
        operation: SyncOperation::parse(&raw.4)?,
        created_at_ms: raw.5,
        attempt_count: raw.6,
        next_attempt_at_ms: raw.7,
        last_error: raw.8,
        state: SyncQueueState::parse(&raw.9)?,
        generation: raw.10,
        lease_until_ms: raw.11,
    })
}

fn load_raw(
    connection: &rusqlite::Connection,
    id: Uuid,
) -> Result<Option<RawSyncQueueItem>, StorageError> {
    Ok(connection
        .query_row(
            &format!("{SELECT_ITEM} WHERE id = ?1"),
            [id.to_string()],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                    row.get(10)?,
                    row.get(11)?,
                ))
            },
        )
        .optional()?)
}

fn enqueue_sync_in_transaction(
    transaction: &Transaction<'_>,
    backend: &str,
    object_type: SyncObjectType,
    object_id: &str,
    operation: SyncOperation,
    now_ms: i64,
    preserve_conflict: bool,
) -> Result<SyncQueueItem, StorageError> {
    let blocked_by_remote_deletion = object_type == SyncObjectType::Conversation
        && operation == SyncOperation::Upsert
        && transaction.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM incoming_remote_deletions
                WHERE backend = ?1 AND conversation_id = ?2
             )",
            params![backend, object_id],
            |row| row.get::<_, bool>(0),
        )?;
    transaction.execute(
        "INSERT INTO sync_queue (
            id, backend, object_type, object_id, operation, created_at_ms,
            attempt_count, next_attempt_at_ms, state, generation
        ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6, 0, ?6,
            CASE WHEN ?8 THEN 'conflict' ELSE 'pending' END, 1
        )
        ON CONFLICT (backend, object_type, object_id, operation) DO UPDATE SET
            attempt_count = CASE
                WHEN ?8 THEN sync_queue.attempt_count
                WHEN (?7 OR sync_queue.remote_create_started) AND sync_queue.state = 'conflict' THEN sync_queue.attempt_count
                ELSE 0
            END,
            next_attempt_at_ms = excluded.next_attempt_at_ms,
            last_error = CASE
                WHEN ?8 THEN ?9
                WHEN (?7 OR sync_queue.remote_create_started) AND sync_queue.state = 'conflict' THEN sync_queue.last_error
                ELSE NULL
            END,
            state = CASE
                WHEN ?8 THEN 'conflict'
                WHEN (?7 OR sync_queue.remote_create_started) AND sync_queue.state = 'conflict' THEN 'conflict'
                ELSE 'pending'
            END,
            generation = sync_queue.generation + 1,
            lease_until_ms = NULL",
        params![
            Uuid::new_v4().to_string(),
            backend,
            object_type.as_str(),
            object_id,
            operation.as_str(),
            now_ms,
            preserve_conflict,
            blocked_by_remote_deletion,
            INCOMING_REMOTE_DELETION_CONFLICT,
        ],
    )?;
    let raw = transaction.query_row(
        &format!(
            "{SELECT_ITEM} WHERE backend = ?1 AND object_type = ?2 AND object_id = ?3 AND operation = ?4"
        ),
        params![backend, object_type.as_str(), object_id, operation.as_str()],
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
                row.get(11)?,
            ))
        },
    )?;
    parse_item(raw)
}

impl SqliteRepository {
    pub fn enqueue_sync(
        &mut self,
        backend: &str,
        object_type: SyncObjectType,
        object_id: &str,
        operation: SyncOperation,
        now_ms: i64,
    ) -> Result<SyncQueueItem, StorageError> {
        let transaction = self.connection.transaction()?;
        let item = enqueue_sync_in_transaction(
            &transaction,
            backend,
            object_type,
            object_id,
            operation,
            now_ms,
            false,
        )?;
        transaction.commit()?;
        Ok(item)
    }

    pub fn clear_incoming_remote_deletion_and_enqueue_sync(
        &mut self,
        backend: &str,
        conversation_id: ConversationId,
        now_ms: i64,
    ) -> Result<SyncQueueItem, StorageError> {
        let transaction = self.connection.transaction()?;
        let conversation_id = conversation_id.to_string();
        transaction.execute(
            "DELETE FROM incoming_remote_deletions WHERE backend = ?1 AND conversation_id = ?2",
            params![backend, conversation_id],
        )?;
        transaction.execute(
            "UPDATE sync_queue SET state = 'pending', attempt_count = 0,
                last_error = NULL, generation = generation + 1, lease_until_ms = NULL
             WHERE backend = ?1 AND object_type = 'conversation' AND object_id = ?2
                AND operation = 'upsert' AND state = 'conflict' AND last_error = ?3",
            params![backend, conversation_id, INCOMING_REMOTE_DELETION_CONFLICT],
        )?;
        let item = enqueue_sync_in_transaction(
            &transaction,
            backend,
            SyncObjectType::Conversation,
            &conversation_id,
            SyncOperation::Upsert,
            now_ms,
            true,
        )?;
        transaction.commit()?;
        Ok(item)
    }

    pub fn update_message_content_and_enqueue_sync(
        &mut self,
        conversation_id: ConversationId,
        message_id: MessageId,
        content_blocks: Vec<ContentBlock>,
        backend: &str,
        updated_at_ms: i64,
    ) -> Result<SyncQueueItem, StorageError> {
        let transaction = self.connection.transaction()?;
        let conversation_id_text = conversation_id.to_string();
        let (policy, instance_id) = transaction
            .query_row(
                "SELECT sync_policy, sync_instance_id FROM conversations WHERE id = ?1",
                [&conversation_id_text],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
            )
            .optional()?
            .ok_or(StorageError::ConversationNotFound(conversation_id))?;
        if super::parse_sync_policy(&policy)? != SyncPolicy::Synced {
            return Err(StorageError::SyncPolicyDoesNotAllowUpload);
        }
        if instance_id.as_deref() != Some(backend) {
            return Err(StorageError::SyncInstanceMismatch);
        }

        let content_blocks_json = serde_json::to_string(&content_blocks)?;
        let message_id_text = message_id.to_string();
        let updated = transaction.execute(
            "UPDATE messages SET content_blocks_json = ?1
             WHERE conversation_id = ?2 AND message_id = ?3",
            params![content_blocks_json, conversation_id_text, message_id_text],
        )?;
        if updated == 0 {
            return Err(StorageError::MessageNotFound {
                conversation_id,
                message_id,
            });
        }
        transaction.execute(
            "UPDATE conversations SET updated_at_ms = MAX(updated_at_ms, ?1)
             WHERE id = ?2",
            params![updated_at_ms, conversation_id_text],
        )?;
        let item = enqueue_sync_in_transaction(
            &transaction,
            backend,
            SyncObjectType::Conversation,
            &conversation_id_text,
            SyncOperation::Upsert,
            updated_at_ms,
            true,
        )?;
        transaction.commit()?;
        Ok(item)
    }

    pub fn save_conversation_and_enqueue_sync(
        &mut self,
        conversation: &Conversation,
        backend: &str,
        now_ms: i64,
    ) -> Result<SyncQueueItem, StorageError> {
        if conversation.sync_policy != conversation_model::SyncPolicy::Synced {
            return Err(StorageError::SyncPolicyDoesNotAllowUpload);
        }
        if conversation.sync_instance_id.as_deref() != Some(backend) {
            return Err(StorageError::SyncInstanceMismatch);
        }
        let transaction = self.connection.transaction()?;
        save_conversation_in_transaction(&transaction, conversation)?;
        let item = enqueue_sync_in_transaction(
            &transaction,
            backend,
            SyncObjectType::Conversation,
            &conversation.id.to_string(),
            SyncOperation::Upsert,
            now_ms,
            true,
        )?;
        transaction.commit()?;
        Ok(item)
    }

    pub fn save_conversation_and_resolve_sync_conflict(
        &mut self,
        conversation: &Conversation,
        backend: &str,
        now_ms: i64,
    ) -> Result<SyncQueueItem, StorageError> {
        if conversation.sync_policy != conversation_model::SyncPolicy::Synced {
            return Err(StorageError::SyncPolicyDoesNotAllowUpload);
        }
        if conversation.sync_instance_id.as_deref() != Some(backend) {
            return Err(StorageError::SyncInstanceMismatch);
        }
        let transaction = self.connection.transaction()?;
        save_conversation_in_transaction(&transaction, conversation)?;
        transaction.execute(
            "UPDATE sync_queue SET remote_create_started = 0
             WHERE backend = ?1 AND object_type = 'conversation' AND object_id = ?2
                AND operation = 'upsert' AND state = 'conflict'",
            params![backend, conversation.id.to_string()],
        )?;
        let item = enqueue_sync_in_transaction(
            &transaction,
            backend,
            SyncObjectType::Conversation,
            &conversation.id.to_string(),
            SyncOperation::Upsert,
            now_ms,
            false,
        )?;
        transaction.commit()?;
        Ok(item)
    }

    pub fn claim_next_sync(
        &mut self,
        backend: &str,
        now_ms: i64,
        lease_duration_ms: i64,
    ) -> Result<Option<SyncQueueItem>, StorageError> {
        let transaction = self.connection.transaction()?;
        let candidate = transaction
            .query_row(
                "SELECT id FROM sync_queue
                 WHERE backend = ?1 AND (
                    (state = 'pending' AND next_attempt_at_ms <= ?2) OR
                    (state = 'processing' AND COALESCE(lease_until_ms, 0) <= ?2)
                 )
                 ORDER BY next_attempt_at_ms, created_at_ms, id LIMIT 1",
                params![backend, now_ms],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let Some(id) = candidate else {
            transaction.commit()?;
            return Ok(None);
        };
        let lease_until_ms = now_ms.saturating_add(lease_duration_ms.max(1));
        let changed = transaction.execute(
            "UPDATE sync_queue SET state = 'processing', attempt_count = attempt_count + 1,
                lease_until_ms = ?1
             WHERE id = ?2 AND (
                (state = 'pending' AND next_attempt_at_ms <= ?3) OR
                (state = 'processing' AND COALESCE(lease_until_ms, 0) <= ?3)
             )",
            params![lease_until_ms, id, now_ms],
        )?;
        let item = if changed == 1 {
            let raw =
                transaction.query_row(&format!("{SELECT_ITEM} WHERE id = ?1"), [id], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                        row.get(9)?,
                        row.get(10)?,
                        row.get(11)?,
                    ))
                })?;
            Some(parse_item(raw)?)
        } else {
            None
        };
        transaction.commit()?;
        Ok(item)
    }

    pub fn schedule_sync_retry(
        &mut self,
        item: &SyncQueueItem,
        next_attempt_at_ms: i64,
        safe_error: &str,
    ) -> Result<bool, StorageError> {
        self.update_claimed_item(
            item,
            "pending",
            Some(next_attempt_at_ms),
            Some(safe_error),
            None,
        )
    }

    pub fn mark_sync_completed(&mut self, item: &SyncQueueItem) -> Result<bool, StorageError> {
        self.update_claimed_item(item, "completed", None, None, None)
    }

    pub fn mark_remote_create_started(
        &mut self,
        item: &SyncQueueItem,
    ) -> Result<bool, StorageError> {
        let changed = self.connection.execute(
            "UPDATE sync_queue SET remote_create_started = 1
             WHERE id = ?1 AND generation = ?2 AND state = 'processing'
                AND lease_until_ms IS ?3",
            params![item.id.to_string(), item.generation, item.lease_until_ms],
        )?;
        Ok(changed == 1)
    }

    pub fn remote_create_started(&self, id: Uuid) -> Result<bool, StorageError> {
        Ok(self.connection.query_row(
            "SELECT remote_create_started FROM sync_queue WHERE id = ?1",
            [id.to_string()],
            |row| row.get(0),
        )?)
    }

    pub fn mark_sync_conflict(
        &mut self,
        item: &SyncQueueItem,
        safe_error: &str,
    ) -> Result<bool, StorageError> {
        self.update_claimed_item(item, "conflict", None, Some(safe_error), None)
    }

    pub fn mark_sync_error(
        &mut self,
        item: &SyncQueueItem,
        safe_error: &str,
    ) -> Result<bool, StorageError> {
        self.update_claimed_item(item, "error", None, Some(safe_error), None)
    }

    fn update_claimed_item(
        &mut self,
        item: &SyncQueueItem,
        state: &str,
        next_attempt_at_ms: Option<i64>,
        last_error: Option<&str>,
        lease_until_ms: Option<i64>,
    ) -> Result<bool, StorageError> {
        let changed = self.connection.execute(
            "UPDATE sync_queue SET state = ?1,
                next_attempt_at_ms = COALESCE(?2, next_attempt_at_ms),
                last_error = ?3, lease_until_ms = ?4,
                remote_create_started = CASE WHEN ?1 = 'completed' THEN 0
                    ELSE remote_create_started END
             WHERE id = ?5 AND generation = ?6 AND state = 'processing'
                AND lease_until_ms IS ?7",
            params![
                state,
                next_attempt_at_ms,
                last_error,
                lease_until_ms,
                item.id.to_string(),
                item.generation,
                item.lease_until_ms,
            ],
        )?;
        Ok(changed == 1)
    }

    pub fn load_sync_item(&self, id: Uuid) -> Result<Option<SyncQueueItem>, StorageError> {
        load_raw(&self.connection, id)?.map(parse_item).transpose()
    }

    pub fn list_sync_items_for_object(
        &self,
        backend: &str,
        object_type: SyncObjectType,
        object_id: &str,
    ) -> Result<Vec<SyncQueueItem>, StorageError> {
        let mut statement = self.connection.prepare(&format!(
            "{SELECT_ITEM} WHERE backend = ?1 AND object_type = ?2 AND object_id = ?3 ORDER BY created_at_ms, id"
        ))?;
        let rows =
            statement.query_map(params![backend, object_type.as_str(), object_id], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                    row.get(10)?,
                    row.get(11)?,
                ))
            })?;
        rows.map(|row| parse_item(row?)).collect()
    }
}
