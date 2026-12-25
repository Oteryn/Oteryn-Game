use super::*;
use serde_json::{Value, json};

const NAME: &str = "r4_pin_test.json";
const QUEST: &str = "oteryn:quest.tibia_tales";

fn document(rows: &[Value]) -> String {
    json!({"schema": 1, "rows": rows}).to_string()
}

#[test]
fn invalid_pin_documents_are_refused_with_their_file_name() -> Result<(), String> {
    let hash = "0a".repeat(32);
    let row =
        |kind: &str, quest: &str, hash: &str| json!({"kind": kind, "quest": quest, "hash": hash});
    let good = row("npc_rules", QUEST, &hash);
    let pins = parse(&[(
        NAME,
        &document(&[good.clone(), row("source_reward", QUEST, &hash)]),
    )])?;
    assert_eq!(pins.npc_rules, [(QUEST.to_owned(), [10; 32])]);
    for rows in [
        vec![],
        vec![good.clone(), good],
        vec![row("unknown", QUEST, &hash)],
        vec![row("npc_rules", "tales", &hash)],
        vec![row("npc_rules", QUEST, "0a")],
        vec![row("npc_rules", QUEST, &"0A".repeat(32))],
        vec![json!({"kind": "npc_rules", "quest": QUEST, "hash": hash, "defaults": {}})],
        vec![
            json!({"kind": "published_reward", "quest": QUEST, "hash": hash,
            "defaults": {"ingots": 0}}),
        ],
        vec![json!({"kind": "outfit_source_action_track", "track": "ingots"})],
    ] {
        let text = document(&rows);
        let error = parse(&[(NAME, &text)])
            .err()
            .ok_or_else(|| format!("accepted {text}"))?;
        assert!(error.starts_with(NAME), "{error}");
    }
    Ok(())
}
