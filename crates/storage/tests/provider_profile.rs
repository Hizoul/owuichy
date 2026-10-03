use omarchy_owui_secret_storage::CredentialId;
use omarchy_owui_storage::{ProviderProfile, SqliteRepository};
use uuid::Uuid;

#[test]
fn provider_profile_persists_a_credential_reference() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let profile = ProviderProfile {
        id: Uuid::new_v4(),
        name: "Local provider".into(),
        base_url: "http://127.0.0.1:9000/v1".into(),
        default_model: Some("test-model".into()),
        credential_id: Some(CredentialId::new()),
        created_at_ms: 10,
        updated_at_ms: 20,
    };

    repository.save_provider_profile(&profile).unwrap();
    let loaded = repository
        .load_provider_profile(profile.id)
        .unwrap()
        .unwrap();

    assert_eq!(loaded, profile);
}

#[test]
fn lists_provider_profiles_by_recent_update() {
    let mut repository = SqliteRepository::open_in_memory().unwrap();
    let older = ProviderProfile {
        id: Uuid::new_v4(),
        name: "Older".into(),
        base_url: "http://localhost:8000/v1".into(),
        default_model: None,
        credential_id: None,
        created_at_ms: 1,
        updated_at_ms: 10,
    };
    let newer = ProviderProfile {
        id: Uuid::new_v4(),
        name: "Newer".into(),
        base_url: "http://localhost:9000/v1".into(),
        default_model: Some("model".into()),
        credential_id: Some(CredentialId::new()),
        created_at_ms: 2,
        updated_at_ms: 20,
    };
    repository.save_provider_profile(&older).unwrap();
    repository.save_provider_profile(&newer).unwrap();

    let profiles = repository.list_provider_profiles().unwrap();

    assert_eq!(profiles.len(), 2);
    assert_eq!(profiles[0].id, newer.id);
    assert_eq!(profiles[1].id, older.id);
}
