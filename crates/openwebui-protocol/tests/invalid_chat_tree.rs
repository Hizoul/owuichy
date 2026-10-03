use omarchy_owui_openwebui_protocol::{from_openwebui_chat, OpenWebUiError};
use serde_json::json;

fn chat() -> serde_json::Value {
    json!({
        "id": "remote-chat",
        "chat": {
            "title": "Tree",
            "history": {
                "currentId": "assistant",
                "messages": {
                    "user": {
                        "id": "user",
                        "parentId": null,
                        "role": "user",
                        "content": "Question",
                        "timestamp": 1_700_000_000_i64
                    },
                    "assistant": {
                        "id": "assistant",
                        "parentId": "user",
                        "role": "assistant",
                        "content": "Answer",
                        "timestamp": 1_700_000_001_i64
                    }
                }
            }
        }
    })
}

#[test]
fn rejects_non_string_parent_ids() {
    let mut remote = chat();
    remote["chat"]["history"]["messages"]["assistant"]["parentId"] = json!(42);

    assert!(matches!(
        from_openwebui_chat(&remote, "instance", None),
        Err(OpenWebUiError::InvalidParentId(_))
    ));
}

#[test]
fn rejects_cycles_in_the_remote_parent_graph() {
    let mut remote = chat();
    remote["chat"]["history"]["messages"]["user"]["parentId"] = json!("assistant");

    assert!(matches!(
        from_openwebui_chat(&remote, "instance", None),
        Err(OpenWebUiError::CyclicRemoteTree)
    ));
}

#[test]
fn rejects_a_current_message_that_is_not_a_leaf() {
    let mut remote = chat();
    remote["chat"]["history"]["currentId"] = json!("user");

    assert!(matches!(
        from_openwebui_chat(&remote, "instance", None),
        Err(OpenWebUiError::CurrentMessageNotLeaf(_))
    ));
}
