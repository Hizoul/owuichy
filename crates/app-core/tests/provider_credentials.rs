use omarchy_owui_app_core::AppCore;
use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use rusqlite::Connection;
use std::path::PathBuf;
use std::process::Command;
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

#[test]
fn unavailable_secret_service_leaves_no_provider_credential_artifact() {
    const PROBE: &str = "OMARCHY_FAIL_CLOSED_CREDENTIAL_DB";
    const SECRET: &str = "synthetic-secret-must-not-reach-disk";
    if let Some(path) = std::env::var_os(PROBE) {
        let mut app = AppCore::open(path).unwrap();
        let result = app.save_provider_profile(
            "Synthetic provider",
            "https://example.invalid/v1",
            Some("test-model".into()),
            Some(SecretValue::new(SECRET)),
        );
        assert!(result.is_err(), "saving without Secret Service must fail");
        return;
    }

    let directory = std::env::temp_dir().join(format!("omarchy-fail-closed-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&directory).unwrap();
    let _cleanup = DirectoryCleanup(directory.clone());
    let database = directory.join("client.sqlite3");
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "unavailable_secret_service_leaves_no_provider_credential_artifact",
            "--nocapture",
        ])
        .env(PROBE, &database)
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            "unix:path=/nonexistent/hermes-test-bus",
        )
        .status()
        .unwrap();
    assert!(status.success(), "unavailable-service probe failed");

    let secret_bytes = SECRET.as_bytes();
    for entry in std::fs::read_dir(&directory).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        assert!(
            !bytes
                .windows(secret_bytes.len())
                .any(|window| window == secret_bytes),
            "credential value must not appear in local database artifacts"
        );
    }
    let connection = Connection::open(&database).unwrap();
    let profile_count: i64 = connection
        .query_row("SELECT COUNT(*) FROM provider_profiles", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(profile_count, 0);
}

struct DirectoryCleanup(PathBuf);

impl Drop for DirectoryCleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
