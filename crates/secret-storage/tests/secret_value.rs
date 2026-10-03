use omarchy_owui_secret_storage::SecretValue;

#[test]
fn credential_debug_output_is_redacted() {
    let credential = SecretValue::new("synthetic-test-value");
    let debug = format!("{credential:?}");

    assert_eq!(debug, "SecretValue([REDACTED])");
    assert!(!debug.contains("synthetic-test-value"));
}
