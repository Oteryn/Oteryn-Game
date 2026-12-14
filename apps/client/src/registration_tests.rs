//! Native registration regressions exercise the route before checking its coverage metadata.
use std::path::Path;

pub(crate) fn assert_handler(
    mechanic: &str,
    status: &str,
    commands: &[u64],
) -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/client-ui/src/features")
        .join(mechanic)
        .join("fixtures/registrations.json");
    let entries: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(fixture)?)?;
    let commands = serde_json::json!(commands);
    let statuses: Vec<_> = entries
        .iter()
        .filter(|entry| entry["kind"] == "handlers" && entry["commands"] == commands)
        .filter_map(|entry| entry["status"].as_str())
        .collect();
    assert_eq!(statuses, [status], "{mechanic} handler for {commands}");
    Ok(())
}
