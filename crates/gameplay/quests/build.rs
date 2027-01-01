mod build_authored_bindings;
mod build_batch3_a;
mod build_npc_programs;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR")?);
    build_authored_bindings::generate_r4_entries(
        &root,
        &out,
        &[
            "authored-bindings",
            "claim-sets",
            "classic-talk",
            "definition-pins",
            "definition-predecessors",
            "hunting-tasks",
            "journals",
            "kill-counters",
            "kill-objectives",
            "mechanic-tables",
            "native-counterparts",
            "native-death-bindings",
            "native-reward-callbacks",
            "npc-callbacks",
            "npc-programmes",
            "npc-source-custody",
            "personal-events",
            "personal-world-programs",
            "published-pins",
            "shared-progress",
            "shared-world-tracks",
            "world-callbacks",
            "world-contributions",
        ],
    )?;
    build_authored_bindings::generate(&root, &out)?;
    index_survey_items(&root, &out)?;
    build_npc_programs::generate(&root, &out)?;
    build_batch3_a::generate(&root, &out)?;
    Ok(())
}

// A negative lookup must not parse all world callbacks while a database pass is held.
// Positive matches still go through the full callback loader and its admission checks.
fn index_survey_items(
    root: &std::path::Path,
    out: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut keys = std::collections::BTreeSet::new();
    let dir = root.join("../../../content/quests/world-callbacks");
    println!("cargo:rerun-if-changed={}", dir.display());
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let doc: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
        for row in doc["callbacks"].as_array().into_iter().flatten() {
            if let Some(key) = row
                .pointer("/effects/survey/item")
                .and_then(serde_json::Value::as_str)
            {
                keys.insert(key.to_owned());
            }
        }
    }
    std::fs::write(out.join("survey-items.json"), serde_json::to_vec(&keys)?)?;
    Ok(())
}
