use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};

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
