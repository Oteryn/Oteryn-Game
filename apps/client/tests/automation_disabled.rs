#![cfg(all(target_os = "linux", not(bevy_shell), not(feature = "e2e-automation")))]

#[test]
fn default_client_ignores_automation_environment() -> Result<(), Box<dyn std::error::Error>> {
    let directory = tempfile::tempdir()?;
    let invalid_scenario = directory.path().join("invalid.toml");
    std::fs::write(&invalid_scenario, "not a scenario")?;
    let event_log = directory.path().join("events.jsonl");
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_oteryn-client"))
        .env_remove("OTERYN_PLATFORM_URL")
        .env("OTERYN_CLIENT_SCENARIO", &invalid_scenario)
        .env("OTERYN_CLIENT_EVENT_LOG", &event_log)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert!(!event_log.exists());
    Ok(())
}
