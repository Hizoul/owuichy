use hybrid_spike::{Conversation, LocalStore, Message, Role, Source};

fn conversation() -> Conversation {
    Conversation {
        id: "local-1".into(),
        title: "Tree".into(),
        current_id: "assistant-a".into(),
        messages: vec![
            Message {
                id: "user-a".into(),
                parent_id: None,
                child_ids: vec!["assistant-a".into()],
                role: Role::User,
                content: "Question".into(),
                timestamp: 1,
                sources: vec![],
            },
            Message {
                id: "assistant-a".into(),
                parent_id: Some("user-a".into()),
                child_ids: vec![],
                role: Role::Assistant,
                content: "Answer".into(),
                timestamp: 2,
                sources: vec![],
            },
        ],
    }
}

#[test]
fn local_store_roundtrips_full_message_tree() {
    let conversation = conversation();
    let mut store = LocalStore::in_memory().unwrap();
    store.save(&conversation).unwrap();
    assert_eq!(store.load(&conversation.id).unwrap(), Some(conversation));
}

#[test]
fn remote_mappings_are_scoped_by_backend_instance() {
    let conversation = conversation();
    let mut store = LocalStore::in_memory().unwrap();
    store.save(&conversation).unwrap();
    store
        .map_remote(&conversation.id, "openwebui.home", "remote-123")
        .unwrap();
    store
        .map_remote(&conversation.id, "openwebui.work", "remote-xyz")
        .unwrap();
    assert_eq!(
        store
            .remote_id(&conversation.id, "openwebui.home")
            .unwrap()
            .as_deref(),
        Some("remote-123")
    );
    assert_eq!(
        store
            .remote_id(&conversation.id, "openwebui.work")
            .unwrap()
            .as_deref(),
        Some("remote-xyz")
    );
    assert_eq!(
        store
            .conversation_id_for_remote("openwebui.home", "remote-123")
            .unwrap()
            .as_deref(),
        Some("local-1")
    );
}

#[test]
fn local_store_roundtrips_message_sources() {
    let mut conversation = conversation();
    conversation.messages[1].sources.push(Source {
        title: "Search result".into(),
        url: "https://example.test/page".into(),
        snippet: Some("A cited snippet".into()),
    });
    let mut store = LocalStore::in_memory().unwrap();
    store.save(&conversation).unwrap();
    let loaded = store.load(&conversation.id).unwrap().unwrap();
    assert_eq!(loaded.messages[1].sources, conversation.messages[1].sources);
}

#[test]
fn message_remote_ids_map_back_to_stable_local_ids() {
    let conversation = conversation();
    let mut store = LocalStore::in_memory().unwrap();
    store.save(&conversation).unwrap();
    store
        .map_message_remote(
            &conversation.id,
            "openwebui.home",
            "assistant-a",
            "remote-message-1",
        )
        .unwrap();
    assert_eq!(
        store
            .local_message_id_for_remote(&conversation.id, "openwebui.home", "remote-message-1")
            .unwrap()
            .as_deref(),
        Some("assistant-a")
    );
    assert_eq!(
        store
            .local_message_id_for_remote(&conversation.id, "openwebui.home", "missing")
            .unwrap(),
        None
    );
    assert_eq!(
        store
            .remote_message_id_for_local(&conversation.id, "openwebui.home", "assistant-a")
            .unwrap()
            .as_deref(),
        Some("remote-message-1")
    );
}
