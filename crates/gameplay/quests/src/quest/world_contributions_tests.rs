use super::*;
use serde_json::{Value, json};

const NAME: &str = "r4_contribution_test.json";
const PUMP: &str = "oteryn:quest-callback/authored-awash-pump-north";
const DONATION: &str = "oteryn:quest-reward/authored/steamship/donation";

fn pump() -> Value {
    json!({
        "quest": "oteryn:quest.awash_world_change",
        "callback": PUMP,
        "item": "oteryn:item.tibia.i12600",
        "counter": {"awash_coal": {
            "position": {"x": 32558, "y": 32007, "floor": -9},
            "appearance": 12666
        }}
    })
}

fn donation() -> Value {
    json!({
        "quest": "oteryn:quest.steamship_world_change",
        "callback": DONATION,
        "item": "oteryn:item.tibia.i12600",
        "counter": {"steamship_coal": {"npc": "oteryn:npc.junkar_thais"}}
    })
}

fn document(rows: &[Value]) -> String {
    json!({"schema": 1, "rows": rows}).to_string()
}

fn changed(row: &Value, pointer: &str, value: Value) -> Result<Value, String> {
    let mut row = row.clone();
    *row.pointer_mut(pointer).ok_or("row field")? = value;
    Ok(row)
}

#[test]
fn invalid_contribution_documents_are_refused_with_their_file_name() -> Result<(), String> {
    parse(&[(NAME, &document(&[pump(), donation()]))])?;
    let mut extra = pump();
    extra["count"] = 2.into();
    for rows in [
        vec![],
        vec![extra],
        vec![pump(), pump()],
        // Another callback on the same map object.
        vec![
            pump(),
            changed(&pump(), "/callback", json!("oteryn:other"))?,
        ],
        vec![changed(&pump(), "/item", json!("oteryn:npc.dronk"))?],
        vec![changed(&pump(), "/quest", json!("awash"))?],
        vec![changed(
            &pump(),
            "/counter/awash_coal/appearance",
            json!(0),
        )?],
        vec![changed(&pump(), "/counter", json!({"tin": {}}))?],
        vec![changed(
            &donation(),
            "/counter/steamship_coal/npc",
            json!("oteryn:item.tibia.i12600"),
        )?],
    ] {
        let text = document(&rows);
        let error = parse(&[(NAME, &text)])
            .err()
            .ok_or_else(|| format!("accepted {text}"))?;
        assert!(error.starts_with(NAME), "{error}");
    }
    Ok(())
}

#[test]
fn a_contribution_must_match_its_bound_callback() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    verify(catalogue)?;
    let check = |row: Value| verify_rows(&parse(&[(NAME, &document(&[row]))])?, catalogue);
    check(pump())?;
    check(donation())?;
    for row in [
        changed(&pump(), "/callback", json!("oteryn:no-such-callback"))?,
        changed(&pump(), "/quest", json!("oteryn:quest.no_such_quest"))?,
        changed(&pump(), "/item", json!("oteryn:item.tibia.i3031"))?,
        changed(&pump(), "/counter/awash_coal/position/x", json!(32559))?,
        changed(&pump(), "/counter/awash_coal/appearance", json!(12667))?,
        changed(
            &donation(),
            "/counter/steamship_coal/npc",
            json!("oteryn:npc.dronk"),
        )?,
        // The World use cannot credit the delivery counter.
        changed(&pump(), "/counter", donation()["counter"].clone())?,
    ] {
        let error = check(row).err().ok_or("accepted a foreign contribution")?;
        assert!(error.starts_with(NAME), "{error}");
    }
    Ok(())
}

#[test]
fn every_contributing_callback_has_its_row() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let bindings = loaded
        .catalogue()
        .authored_bindings
        .as_ref()
        .ok_or("bindings")?;
    let contributing: BTreeSet<_> = bindings
        .world
        .iter()
        .filter(|callback| pump_coal(callback) == Some(1))
        .map(|callback| callback.key.as_str())
        .chain(
            bindings
                .rewards
                .iter()
                .filter(|callback| ship_coal(callback) == Some(1))
                .map(|callback| callback.key.as_str()),
        )
        .collect();
    let rows: BTreeSet<_> = rows()?
        .iter()
        .map(|(_, row)| row.callback.as_str())
        .collect();
    assert!(rows.contains(PUMP) && rows.contains(DONATION));
    assert_eq!(contributing, rows);
    Ok(())
}

thread_local! {
    /// Stands in for the parse error of a shipped document, on this test's thread only.
    static REFUSAL: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn refusal() -> Option<String> {
    REFUSAL.with_borrow(Clone::clone)
}

/// The empty revision fails the lowering, so only a check ahead of it names the document.
#[test]
fn an_invalid_document_refuses_both_quest_loads_before_lowering() -> Result<(), String> {
    use crate::quest::{
        authored_bindings::Bindings,
        loader::{
            QuestLoadError, load_embedded_quest_state, load_embedded_quest_state_with_bindings,
        },
    };

    let refused = parse(&[(NAME, "{}")]).err().ok_or("accepted {}")?;
    assert!(refused.starts_with(NAME), "{refused}");
    let bindings = Bindings::parse_documents(&[])?;
    REFUSAL.set(Some(refused.clone()));
    let errors = [
        load_embedded_quest_state("").err(),
        load_embedded_quest_state_with_bindings("", &bindings).err(),
    ];
    REFUSAL.set(None);
    for error in errors {
        assert_eq!(error, Some(QuestLoadError::Json(refused.clone())));
    }
    Ok(())
}
