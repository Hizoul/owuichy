use omarchy_owui_app_core::AppCore;
use omarchy_owui_openwebui_protocol::OpenWebUiAuth;
use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use std::path::PathBuf;
use uuid::Uuid;

struct Database(PathBuf);

impl Drop for Database {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct Credentials(Vec<CredentialId>);

impl Drop for Credentials {
    fn drop(&mut self) {
        for id in &self.0 {
            let _ = KeyringSecretStore.delete(*id);
        }
    }
}

#[test]
#[ignore = "requires an unlocked session Secret Service"]
fn saving_same_openwebui_endpoint_replaces_secret_without_duplicate_profile() {
    let path = std::env::temp_dir().join(format!(
        "omarchy-instance-upsert-{}.sqlite3",
        Uuid::new_v4()
    ));
    let _database = Database(path.clone());
    let mut app = AppCore::open(path).unwrap();
    let first = app
        .save_openwebui_instance(
            "Primary",
            "https://chat.example.test",
            OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-old-key")),
        )
        .unwrap();
    let mut cleanup = Credentials(vec![first.credential_id]);
    let second = app
        .save_openwebui_instance(
            "Primary",
            "https://chat.example.test",
            OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-new-key")),
        )
        .unwrap();
    cleanup.0.push(second.credential_id);
    let secret_store = KeyringSecretStore;
    let old_secret = secret_store.retrieve(first.credential_id).unwrap();
    let new_secret = secret_store
        .retrieve(second.credential_id)
        .unwrap()
        .unwrap();
    let instances = app.list_openwebui_instances().unwrap();

    assert_eq!(instances.len(), 1);
    assert_eq!(first.id, second.id);
    assert_ne!(first.credential_id, second.credential_id);
    assert!(old_secret.is_none());
    assert_eq!(new_secret.expose_secret(), "synthetic-new-key");
}
