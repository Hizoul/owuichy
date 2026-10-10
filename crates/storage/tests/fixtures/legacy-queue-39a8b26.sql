-- Exact from_connection DDL from crates/storage/src/lib.rs at
-- 39a8b26c5f23e76ee3cada66994bd531f94b68ce (parent of 15674372).
CREATE TABLE IF NOT EXISTS conversations (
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
                ON sync_queue(backend, object_type, object_id);
