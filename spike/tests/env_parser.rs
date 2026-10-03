use hybrid_spike::parse_env_value;

#[test]
fn parses_named_export_and_quoted_values_without_interpreting_them() {
    let contents =
        "# example\nexport OWUI_USER = 'demo@example.test'\nOWUI_PW=\"not-a-real-secret # 123\"\n";
    assert_eq!(
        parse_env_value(contents, "OWUI_USER").as_deref(),
        Some("demo@example.test")
    );
    assert_eq!(
        parse_env_value(contents, "OWUI_PW").as_deref(),
        Some("not-a-real-secret # 123")
    );
}

#[test]
fn ignores_malformed_and_unrelated_lines() {
    assert_eq!(
        parse_env_value("not-an-assignment\nOTHER=value\nWANTED=found\n", "WANTED").as_deref(),
        Some("found")
    );
}
