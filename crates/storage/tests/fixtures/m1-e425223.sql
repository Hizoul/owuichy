-- Native-storage baseline: e425223cd83e1b40137a514d9a535d4b43b0194c
-- DDL copied verbatim from crates/storage/src/lib.rs:58-103.
-- Synthetic rows use that revision's conversation-model serialization.
-- No real account, credential, server mapping, or inference target is used.
CREATE TABLE IF NOT EXISTS conversations (
                id TEXT PRIMARY KEY NOT NULL,
                title TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                active_message_id TEXT,
                remote_mappings_json TEXT NOT NULL,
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

PRAGMA foreign_keys=ON;
BEGIN;
INSERT INTO conversations VALUES (
 '00000000-0000-4000-8000-000000000001', 'Heritage title', 100, 200,
 '00000000-0000-4000-8000-000000000004', '{"historical-instance":"historical-chat"}');
INSERT INTO messages (conversation_id,message_id,parent_message_id,role_json,timestamp_ms,provider,model,content_blocks_json,metadata_json) VALUES
 ('00000000-0000-4000-8000-000000000001','00000000-0000-4000-8000-000000000002',NULL,'"user"',101,NULL,NULL,'[{"type":"text","value":"Legacy question"}]','{"opaque":"preserve-user"}'),
 ('00000000-0000-4000-8000-000000000001','00000000-0000-4000-8000-000000000003','00000000-0000-4000-8000-000000000002','"assistant"',102,'historical-provider','historical-model','[{"type":"reasoning","value":"Archived reasoning"},{"type":"text","value":"Sibling answer"}]','{"opaque":"preserve-sibling"}'),
 ('00000000-0000-4000-8000-000000000001','00000000-0000-4000-8000-000000000004','00000000-0000-4000-8000-000000000002','"assistant"',103,'historical-provider','historical-model','[{"type":"text","value":"Active response"}]','{"opaque":"preserve-active"}');
INSERT INTO provider_profiles VALUES ('00000000-0000-4000-8000-000000000005','Historical provider','http://127.0.0.1:9/v1','historical-model',NULL,90,99);
COMMIT;
