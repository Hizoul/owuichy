use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use std::process::Command;

struct Cleanup<'a> {
    store: &'a KeyringSecretStore,
    id: CredentialId,
}

impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        let _ = self.store.delete(self.id);
    }
}

#[test]
#[ignore = "requires an unlocked session Secret Service"]
fn secret_service_round_trip_and_delete() {
    let store = KeyringSecretStore;
    let id = CredentialId::new();
    let _cleanup = Cleanup { store: &store, id };
    let original = SecretValue::new("temporary-test-credential");

    store
        .store(id, &original)
        .expect("store synthetic credential");
    let retrieved = store
        .retrieve(id)
        .expect("retrieve synthetic credential")
        .expect("credential exists");
    let matches = retrieved.expose_secret() == original.expose_secret();
    drop(retrieved);

    store.delete(id).expect("delete synthetic credential");
    let removed = store
        .retrieve(id)
        .expect("lookup deleted credential")
        .is_none();

    assert!(matches);
    assert!(removed);
}

#[test]
fn unavailable_secret_service_fails_closed_without_a_plaintext_fallback() {
    const PROBE: &str = "OMARCHY_SECRET_SERVICE_UNAVAILABLE_PROBE";
    if std::env::var_os(PROBE).is_some() {
        let store = KeyringSecretStore;
        let id = CredentialId::new();
        let secret = SecretValue::new("synthetic-unavailable-service-probe");
        let result = store.store(id, &secret);
        if result.is_ok() {
            let _ = store.delete(id);
        }
        assert!(
            result.is_err(),
            "credential storage must fail when D-Bus is unavailable"
        );
        return;
    }

    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "unavailable_secret_service_fails_closed_without_a_plaintext_fallback",
            "--nocapture",
        ])
        .env(PROBE, "1")
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            "unix:path=/nonexistent/hermes-test-bus",
        )
        .status()
        .unwrap();
    assert!(status.success(), "unavailable-service probe failed");
}
