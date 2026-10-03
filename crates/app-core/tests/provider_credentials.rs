use omarchy_owui_app_core::AppCore;
use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use std::path::PathBuf;
use uuid::Uuid;

struct TemporaryDatabase(PathBuf);

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct CredentialCleanup<'a> {
    store: &'a KeyringSecretStore,
    id: CredentialId,
}

impl Drop for CredentialCleanup<'_> {
    fn drop(&mut self) {
        let _ = self.store.delete(self.id);
    }
}

#[test]
#[ignore = "requires an unlocked session Secret Service"]
fn app_core_stores_provider_credential_outside_sqlite() {
    let path = std::env::temp_dir().join(format!("omarchy-credential-{}.sqlite3", Uuid::new_v4()));
    let _database_cleanup = TemporaryDatabase(path.clone());
    let mut app = AppCore::open(&path).unwrap();
    let original = SecretValue::new("temporary-app-core-test-key");
    let profile = app
        .save_provider_profile(
            "Synthetic cloud provider",
            "https://example.invalid/v1",
            Some("test-model".into()),
            Some(original),
        )
        .unwrap();
    let credential_id = profile.credential_id.expect("credential reference");
    let _credential_cleanup = CredentialCleanup {
        store: app.credential_store(),
        id: credential_id,
    };
    let retrieved = app
        .credential_store()
        .retrieve(credential_id)
        .unwrap()
        .expect("stored credential");
    let matches = retrieved.expose_secret() == "temporary-app-core-test-key";
    drop(retrieved);

    app.credential_store().delete(credential_id).unwrap();
    assert!(matches);
}
