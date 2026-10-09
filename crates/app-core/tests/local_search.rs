use conversation_model::{ContentBlock, Conversation, MessageRole, SyncPolicy};
use omarchy_owui_app_core::AppCore;
use omarchy_owui_storage::SqliteRepository;
use std::path::PathBuf;
use uuid::Uuid;

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn local_search_includes_temporary_session_messages_without_persisting_them() {
    let path = std::env::temp_dir().join(format!("omarchy-search-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.create_conversation("Ephemeral title").unwrap();
    let message_id = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![ContentBlock::Text("ephemeralneedle result".into())],
            None,
            None,
        )
        .unwrap();
    let second_message_id = app
        .append_message(
            &mut conversation,
            Some(message_id),
            MessageRole::Assistant,
            vec![ContentBlock::Text("ephemeralneedle second result".into())],
            None,
            None,
        )
        .unwrap();
    app.set_conversation_sync_policy(conversation.id, SyncPolicy::Temporary, None)
        .unwrap();

    let results = app.search_conversations("ephemeralneedle", 10).unwrap();

    assert_eq!(results.len(), 2);
    assert!(results
        .iter()
        .all(|result| result.conversation_id == conversation.id));
    assert!(results
        .iter()
        .any(|result| result.message_id == Some(message_id)));
    assert!(results
        .iter()
        .any(|result| result.message_id == Some(second_message_id)));
    assert!(app.load_conversation(conversation.id).unwrap().is_some());
    let persisted = SqliteRepository::open(&path).unwrap();
    assert!(persisted
        .load_conversation(conversation.id)
        .unwrap()
        .is_none());
    drop(persisted);
    app.set_conversation_sync_policy(conversation.id, SyncPolicy::LocalOnly, None)
        .unwrap();
    let mut persisted = SqliteRepository::open(&path).unwrap();
    persisted.delete_conversation(conversation.id).unwrap();
}

#[test]
fn local_search_finds_persisted_message_and_returns_readable_excerpt() {
    let path =
        std::env::temp_dir().join(format!("omarchy-search-local-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let mut conversation = app.create_conversation("Searchable local chat").unwrap();
    let message_id = app
        .append_message(
            &mut conversation,
            None,
            MessageRole::User,
            vec![ContentBlock::Text("indexable comet result".into())],
            None,
            None,
        )
        .unwrap();

    let results = app.search_conversations("comet", 10).unwrap();

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].conversation_id, conversation.id);
    assert_eq!(results[0].message_id, Some(message_id));
    assert!(results[0].excerpt.contains("indexable comet result"));
}

#[test]
fn local_search_finds_archived_chat_beyond_recent_sidebar_limit() {
    let path =
        std::env::temp_dir().join(format!("omarchy-search-large-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let (archived_id, archived_message_id) = {
        let mut repository = SqliteRepository::open(&path).unwrap();
        let mut archived = Conversation::new("Archived conversation");
        let archived_message_id = archived
            .append_message(
                None,
                MessageRole::User,
                vec![ContentBlock::Text("uniquearchiveprobe".into())],
                None,
                None,
            )
            .unwrap();
        archived.updated_at_ms = 1;
        let archived_id = archived.id;
        repository.save_conversation(&archived).unwrap();

        for index in 0..205 {
            let mut recent = Conversation::new(format!("Recent conversation {index}"));
            recent
                .append_message(
                    None,
                    MessageRole::User,
                    vec![ContentBlock::Text(format!("ordinary message {index}"))],
                    None,
                    None,
                )
                .unwrap();
            recent.updated_at_ms = index + 2;
            repository.save_conversation(&recent).unwrap();
        }
        (archived_id, archived_message_id)
    };

    let app = AppCore::open(&path).unwrap();
    let recent = app.list_conversations(200).unwrap();
    assert_eq!(recent.len(), 200);
    assert!(!recent
        .iter()
        .any(|conversation| conversation.id == archived_id));

    let results = app.search_conversations("uniquearchiveprobe", 10).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].conversation_id, archived_id);
    assert_eq!(results[0].message_id, Some(archived_message_id));
}

#[test]
fn history_pages_include_renamed_unloaded_chats_without_repeating_loaded_ids() {
    let path =
        std::env::temp_dir().join(format!("omarchy-history-pages-{}.sqlite3", Uuid::new_v4()));
    let _cleanup = TemporaryDatabase(path.clone());
    let (archived_id, recent_ids) = {
        let mut repository = SqliteRepository::open(&path).unwrap();
        let mut archived = Conversation::new("Archived");
        archived.updated_at_ms = 1;
        let archived_id = archived.id;
        repository.save_conversation(&archived).unwrap();

        let mut recent_ids = Vec::new();
        for index in 0..205 {
            let mut recent = Conversation::new(format!("Recent {index}"));
            recent.updated_at_ms = index + 2;
            recent_ids.push(recent.id);
            repository.save_conversation(&recent).unwrap();
        }
        (archived_id, recent_ids)
    };

    let mut app = AppCore::open(&path).unwrap();
    let first_page = app.list_conversations(200).unwrap();
    let loaded_ids = first_page
        .iter()
        .map(|conversation| conversation.id)
        .collect::<Vec<_>>();
    assert!(!loaded_ids.contains(&archived_id));

    app.rename_conversation(archived_id, "Renamed while browsing")
        .unwrap();
    let older_page = app.list_conversations_excluding(201, &loaded_ids).unwrap();

    assert_eq!(older_page.len(), 6);
    assert_eq!(older_page[0].id, archived_id);
    assert_eq!(older_page[0].title, "Renamed while browsing");
    assert!(older_page
        .iter()
        .all(|conversation| !loaded_ids.contains(&conversation.id)));
    let all_ids = loaded_ids
        .iter()
        .chain(older_page.iter().map(|conversation| &conversation.id))
        .copied()
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(all_ids.len(), 206);
    assert_eq!(recent_ids.len(), 205);
}

#[test]
fn history_page_refresh_excludes_newly_created_recent_conversations() {
    let path = std::env::temp_dir().join(format!(
        "omarchy-history-refresh-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _cleanup = TemporaryDatabase(path.clone());
    {
        let mut repository = SqliteRepository::open(&path).unwrap();
        for index in 0..205 {
            let mut conversation = Conversation::new(format!("Recent {index}"));
            conversation.updated_at_ms = index + 1;
            repository.save_conversation(&conversation).unwrap();
        }
    }

    let mut app = AppCore::open(&path).unwrap();
    let loaded_ids = app
        .list_conversations(200)
        .unwrap()
        .into_iter()
        .map(|conversation| conversation.id)
        .collect::<Vec<_>>();
    let new_conversation = app.create_conversation("Created while browsing").unwrap();
    let new_id = new_conversation.id;

    let refreshed_head = app.list_conversations(200).unwrap();
    assert_eq!(refreshed_head[0].id, new_id);
    let mut excluded = loaded_ids;
    excluded.extend(refreshed_head.iter().map(|conversation| conversation.id));
    let older_page = app.list_conversations_excluding(201, &excluded).unwrap();

    assert!(!older_page
        .iter()
        .any(|conversation| conversation.id == new_id));
    assert!(older_page
        .iter()
        .all(|conversation| !excluded.contains(&conversation.id)));
}
