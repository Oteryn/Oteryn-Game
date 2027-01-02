//! Which callback rows answer for what a map object shows.
use super::{LiveTarget, check_pairs, valid};
use crate::quest::world_callbacks::{Callback, parse};
use serde_json::{Value, json};

const SOURCE: &str = "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/bigfoot_burden/actions_spores.lua:1-36";

fn row(name: &str, shows: &[u16]) -> Result<LiveTarget, String> {
    let row: LiveTarget = serde_json::from_value(json!({
        "callback": format!("oteryn:quest-callback/test/{name}"), "shows": shows,
        "sources": [SOURCE]
    }))
    .map_err(|error| error.to_string())?;
    row.check().map(|()| row)
}

/// Read with an object of its own, which the caller of this kind may not have.
fn callback(name: &str, tool: Value) -> Result<Callback, String> {
    let at = json!({"x": 32846, "y": 31822, "floor": -14});
    let rows = parse(
        &json!({"schema": 1, "callbacks": [{
            "key": format!("oteryn:quest-callback/test/{name}"),
            "quest": "oteryn:quest.bigfoot_s_burden_quest",
            "trigger": "use",
            "selector": {"native": {"position": at, "ordinal": 2, "appearance": 15830}},
            "lever": null, "reversible": false, "passages": [], "teleport": null,
            "storage": [{
                "track": "oteryn:quest-progress/quest/u9_60/bigfoots_burden/spore_count",
                "minimum": 0, "maximum": 3, "set": 0
            }],
            "offerings": [], "return_on_failure": false, "requires_world_admission": true,
            "item_on_target": tool, "sources": [SOURCE]
        }]})
        .to_string(),
    )?;
    rows.into_iter().next().ok_or_else(|| "no row".into())
}

fn unplaced(name: &str, tool: Value) -> Result<Callback, String> {
    let mut callback = callback(name, tool)?;
    callback.selector.native = None;
    Ok(callback)
}

fn kit(item: u16, other: Option<u16>) -> Value {
    json!({
        "item": format!("oteryn:item.tibia.i{item}"), "count": 1, "selected_instance": true,
        "alternatives": other.map(|item| format!("oteryn:item.tibia.i{item}")).into_iter().collect::<Vec<_>>(),
        "replacement": "oteryn:item.tibia.i15817"
    })
}

#[test]
fn a_row_names_its_forms_or_takes_the_rest() -> Result<(), String> {
    let spores = row("spores", &[15705, 15706])?;
    assert!(spores.takes(15706) && !spores.takes(15704) && !spores.takes_the_rest());
    let rest = row("rest", &[])?;
    assert!(rest.takes_the_rest() && !rest.takes(15706));
    assert!(row("zero", &[0]).is_err());
    assert!(row("twice", &[15705, 15705]).is_err());
    Ok(())
}

#[test]
fn a_live_row_has_a_chosen_tool_and_no_object_of_its_own() -> Result<(), String> {
    assert!(valid(&unplaced("spores", kit(15818, None))?));
    assert!(!valid(&callback("spores", kit(15818, None))?));
    let mut lever = unplaced("spores", kit(15818, None))?;
    lever.reversible = true;
    assert!(!valid(&lever));
    let mut any_carried = unplaced("spores", kit(15818, None))?;
    if let Some(tool) = &mut any_carried.item_on_target {
        tool.selected_instance = false;
    }
    assert!(!valid(&any_carried));
    Ok(())
}

#[test]
fn one_tool_on_one_object_has_one_answer() -> Result<(), String> {
    let first = unplaced("first", kit(15818, Some(15819)))?;
    let second = unplaced("second", kit(15819, None))?;
    let other_tool = unplaced("second", kit(15820, None))?;
    let rows =
        |left: &[u16], right: &[u16]| Ok::<_, String>([row("first", left)?, row("second", right)?]);
    let pair = [first.clone(), second];
    assert!(check_pairs(&rows(&[15705], &[15706])?, &pair).is_ok());
    assert!(check_pairs(&rows(&[15705], &[])?, &pair).is_ok());
    assert!(check_pairs(&rows(&[15705], &[15705, 15706])?, &pair).is_err());
    assert!(check_pairs(&rows(&[], &[])?, &pair).is_err());
    let apart = [first, other_tool];
    assert!(check_pairs(&rows(&[], &[])?, &apart).is_ok());
    Ok(())
}
