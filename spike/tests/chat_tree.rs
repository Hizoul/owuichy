use hybrid_spike::{
    to_openai_messages, to_openwebui_chat, to_openwebui_chat_with_mappings, Conversation, Message,
    Role,
};

#[test]
fn chat_export_preserves_message_tree_and_active_branch() {
    let conversation = Conversation {
        id: "local-conversation".into(),
        title: "Spike test".into(),
        current_id: "assistant-b".into(),
        messages: vec![
            Message {
                id: "user-a".into(),
                parent_id: None,
                child_ids: vec!["assistant-a".into(), "assistant-b".into()],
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
                content: "Alternate answer".into(),
                timestamp: 2,
                sources: vec![],
            },
            Message {
                id: "assistant-b".into(),
                parent_id: Some("user-a".into()),
                child_ids: vec![],
                role: Role::Assistant,
                content: "Selected answer".into(),
                timestamp: 3,
                sources: vec![],
            },
        ],
    };

    let exported = to_openwebui_chat(&conversation, "nemotron-3-nano:30b-cloud").unwrap();
    let chat = &exported["chat"];
    assert_eq!(chat["history"]["currentId"], "assistant-b");
    assert_eq!(
        chat["history"]["messages"]["user-a"]["childrenIds"][0],
        "assistant-a"
    );
    assert_eq!(
        chat["history"]["messages"]["user-a"]["childrenIds"][1],
        "assistant-b"
    );
    assert_eq!(
        chat["history"]["messages"]["assistant-b"]["parentId"],
        "user-a"
    );
    assert_eq!(chat["messages"][2]["content"], "Selected answer");
    let provider_messages = to_openai_messages(&conversation).unwrap();
    assert_eq!(provider_messages.len(), 2);
    assert_eq!(provider_messages[1]["content"], "Selected answer");
    let id_map = std::collections::HashMap::from([
        ("user-a".to_owned(), "remote-u".to_owned()),
        ("assistant-a".to_owned(), "remote-a1".to_owned()),
        ("assistant-b".to_owned(), "remote-a2".to_owned()),
    ]);
    let mapped = to_openwebui_chat_with_mappings(&conversation, "model", &id_map).unwrap();
    assert_eq!(mapped["chat"]["history"]["currentId"], "remote-a2");
    assert_eq!(
        mapped["chat"]["history"]["messages"]["remote-u"]["childrenIds"][1],
        "remote-a2"
    );
    assert_eq!(
        mapped["chat"]["history"]["messages"]["remote-a2"]["parentId"],
        "remote-u"
    );
}

#[test]
fn ignores_sources_from_incomplete_search_calls() {
    use hybrid_spike::from_openwebui_chat;
    use std::collections::HashMap;

    let response = serde_json::json!({
        "chat": {
            "title": "Pending search",
            "history": {
                "currentId": "remote-a",
                "messages": {
                    "remote-a": {
                        "id": "remote-a",
                        "parentId": null,
                        "childrenIds": [],
                        "role": "assistant",
                        "content": "Still searching",
                        "timestamp": 1,
                        "output": [
                            {"type":"function_call", "name":"search_web", "call_id":"pending-1", "status":"in_progress"},
                            {"type":"function_call_output", "call_id":"pending-1", "status":"completed", "output":[{"type":"text", "text":"[{\"title\":\"Partial\",\"link\":\"https://partial.test\"}]"}]}
                        ]
                    }
                }
            }
        }
    });
    let mapping = HashMap::from([("remote-a".to_owned(), "local-a".to_owned())]);
    let conversation = from_openwebui_chat(&response, "local-chat", &mapping).unwrap();
    assert!(conversation.messages[0].sources.is_empty());
}

#[test]
fn imports_remote_tree_using_independent_local_message_ids() {
    use hybrid_spike::from_openwebui_chat;
    use std::collections::HashMap;

    let mut remote = serde_json::json!({
        "chat": {
            "title": "Hybrid spike",
            "history": {
                "currentId": "remote-a2",
                "messages": {
                    "remote-u1": {"id":"remote-u1", "parentId":null, "childrenIds":["remote-a1"], "role":"user", "content":"2 + 2?", "timestamp":1},
                    "remote-a1": {"id":"remote-a1", "parentId":"remote-u1", "childrenIds":["remote-u2"], "role":"assistant", "content":"4", "timestamp":2},
                    "remote-u2": {"id":"remote-u2", "parentId":"remote-a1", "childrenIds":["remote-a2"], "role":"user", "content":"new msg", "timestamp":3},
                    "remote-a2": {"id":"remote-a2", "parentId":"remote-u2", "childrenIds":[], "role":"assistant", "content":"How can I help?", "timestamp":4, "sources":[], "output":[{"type":"function_call", "name":"search_web", "call_id":"search-1", "arguments":"{}", "status":"completed"}, {"type":"function_call_output", "call_id":"search-1", "output":[{"type":"text", "text":"[{\\\"title\\\":\\\"Search source\\\",\\\"link\\\":\\\"https://example.test\\\",\\\"snippet\\\":\\\"Source snippet\\\"}]"}], "status":"completed"}]}
                }
            }
        }
    });
    remote["chat"]["history"]["messages"]["remote-a2"]["output"][1]["output"][0]["text"] =
        serde_json::json!([{"title":"Search source", "link":"https://example.test", "snippet":"Source snippet"}]).to_string().into();
    let id_map = HashMap::from([
        ("remote-u1".to_owned(), "local-u1".to_owned()),
        ("remote-a1".to_owned(), "local-a1".to_owned()),
        ("remote-u2".to_owned(), "local-u2".to_owned()),
        ("remote-a2".to_owned(), "local-a2".to_owned()),
    ]);

    let conversation = from_openwebui_chat(&remote, "local-conversation", &id_map).unwrap();
    assert_eq!(conversation.current_id, "local-a2");
    assert_eq!(conversation.messages.len(), 4);
    assert_eq!(conversation.messages[2].id, "local-u2");
    assert_eq!(conversation.messages[2].content, "new msg");
    assert_eq!(
        conversation.messages[2].parent_id.as_deref(),
        Some("local-a1")
    );
    assert_eq!(
        conversation.messages[3].parent_id.as_deref(),
        Some("local-u2")
    );
    assert_eq!(conversation.messages[3].sources.len(), 1);
    assert_eq!(conversation.messages[3].sources[0].title, "Search source");
    assert_eq!(
        conversation.messages[3].sources[0].url,
        "https://example.test"
    );
}
