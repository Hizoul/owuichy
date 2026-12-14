use owuichy_storage::SqliteRepository;

#[test]
fn skipped_remote_chats_round_trip_and_update() {
    let repository = SqliteRepository::open_in_memory().unwrap();
    repository
        .mark_remote_chat_skipped("b", "chat-1", 10, 1)
        .unwrap();
    repository
        .mark_remote_chat_skipped("b", "chat-2", 20, 1)
        .unwrap();
    repository
        .mark_remote_chat_skipped("b", "chat-1", 30, 1)
        .unwrap();
    repository
        .mark_remote_chat_skipped("other", "chat-9", 1, 1)
        .unwrap();

    let skipped = repository.load_skipped_remote_chats("b", 1).unwrap();
    assert_eq!(skipped.len(), 2);
    assert_eq!(skipped["chat-1"], 30);

    // A newer importer ignores records made under older rules.
    assert!(repository
        .load_skipped_remote_chats("b", 2)
        .unwrap()
        .is_empty());
    repository.clear_skipped_remote_chat("b", "chat-1").unwrap();
    assert_eq!(
        repository.load_skipped_remote_chats("b", 1).unwrap().len(),
        1
    );
}
