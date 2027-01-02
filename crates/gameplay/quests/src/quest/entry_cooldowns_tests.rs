//! Which cooldowns a document may hold and which levers can write one.
use super::{EntryCooldown, check_levers};
use crate::quest::world_callbacks::load;
use serde_json::{Value, json};

const LEVERS: [(&str, &str); 5] = [
    ("ghulosh", "ghulosh"),
    ("gorzindel", "gorzindel"),
    ("lokathmor", "lokathmor"),
    ("mazzinor", "mazzinor"),
    ("oberon", "grand_master_oberon"),
];

fn row(lever: &str, boss: &str, change: (&str, Value)) -> Result<EntryCooldown, String> {
    let mut row = json!({
        "callback": format!("oteryn:quest-callback/secret-library/{lever}"),
        "boss": format!("oteryn:creature.{boss}"), "boss_key": format!("oteryn:boss.{boss}"),
        "name": "Boss", "cooldown_s": 72_000, "sources": ["fixture"]
    });
    row[change.0] = change.1;
    let row: EntryCooldown = serde_json::from_value(row).map_err(|error| error.to_string())?;
    row.check().map(|()| row)
}

#[test]
fn a_cooldown_has_the_key_of_its_boss() {
    for change in [
        ("boss_key", json!("oteryn:boss.mazzinor")),
        ("boss_key", json!("ghulosh")),
        ("boss", json!("oteryn:boss.ghulosh")),
        ("name", json!(" ")),
        ("cooldown_s", json!(0)),
        ("cooldown_s", json!(31 * 24 * 60 * 60)),
        ("sources", json!([])),
        ("limit_ms", json!(1)),
    ] {
        assert!(row("ghulosh", "ghulosh", change).is_err());
    }
}

#[test]
fn the_library_levers_can_write_their_cooldowns() -> Result<(), String> {
    let callbacks = load()?;
    let plain = || ("name", json!("Boss"));
    for (lever, boss) in LEVERS {
        let rows = [row(lever, boss, plain())?];
        check_levers(&rows, &callbacks)?;
        let lever = callbacks
            .iter()
            .find(|callback| callback.key == rows[0].callback)
            .ok_or("lever")?;
        let mut personal = lever.clone();
        personal.effects.encounter = None;
        assert!(check_levers(&rows, &[personal]).is_err());
    }
    let foreign = [row("ghulosh", "mazzinor", plain())?];
    assert!(check_levers(&foreign, &callbacks).is_err());
    Ok(())
}
