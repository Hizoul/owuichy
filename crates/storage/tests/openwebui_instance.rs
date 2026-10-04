use omarchy_owui_secret_storage::CredentialId;
use omarchy_owui_storage::{OpenWebUiAuthMode, OpenWebUiInstance, SqliteRepository};
use uuid::Uuid;

#[test]
fn openwebui_instance_persists_credential_reference_and_capabilities() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let instance = OpenWebUiInstance {
        id: Uuid::new_v4(),
        name: "Work Open WebUI".into(),
        base_url: "https://chat.example.test".into(),
        email: Some("user@example.test".into()),
        auth_mode: OpenWebUiAuthMode::Password,
        credential_id: CredentialId::new(),
        server_version: Some("0.11.4".into()),
        web_search: Some(true),
        websocket: Some(true),
        model_ids: vec!["model-a".into(), "model-b".into()],
        created_at_ms: 10,
        updated_at_ms: 20,
    };

    repository.save_openwebui_instance(&instance).unwrap();
    let loaded = repository
        .load_openwebui_instance(instance.id)
        .unwrap()
        .unwrap();
    let listed = repository.list_openwebui_instances().unwrap();

    assert_eq!(loaded, instance);
    assert_eq!(listed, vec![instance]);
}
