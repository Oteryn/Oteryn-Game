//! What a permitted row may still not do.
use super::{Form, area_tool, pays_one_step, plays_in_area};
use crate::quest::world_callbacks::{Callback, Trigger, parse};
use serde_json::{Value, json};

/// Read without the part that needs the permit; each test adds it.
fn row(name: &str, trigger: &str, tool: Value) -> Result<Callback, String> {
    let at = json!({"x": 32808, "y": 32765, "floor": -10});
    let native = tool
        .is_object()
        .then(|| json!({"position": at, "ordinal": 0, "appearance": 9856}));
    let rows = parse(
        &json!({"schema": 1, "callbacks": [{
            "key": format!("oteryn:quest-callback/test/{name}"),
            "quest": "oteryn:quest.the_secret_library_quest",
            "trigger": trigger, "selector": {"position": at, "ordinal": 0, "native": native},
            "lever": null, "reversible": false, "passages": [], "teleport": null,
            "storage": [{
                "track": "oteryn:quest-progress/quest/u11_80/the_secret_library/asuras/questline",
                "minimum": 5, "maximum": 5, "set": 6
            }],
            "offerings": [], "return_on_failure": false, "requires_world_admission": true,
            "item_on_target": tool, "sources": ["fixture"]
        }]})
        .to_string(),
    )?;
    rows.into_iter().next().ok_or_else(|| "no row".into())
}

#[test]
fn a_kept_tool_plays_and_moves_nothing() -> Result<(), String> {
    // Crystal actions_bonefiddle.lua:30-36.
    let fiddle = row(
        "bone-fiddle",
        "use",
        json!({
            "item": "oteryn:item.tibia.i28493", "count": 1, "reusable": true,
            "selected_instance": true
        }),
    )?;
    assert!(plays_in_area(&fiddle));
    // The key itself has no row.
    assert!(!area_tool(&fiddle));
    let mut spent = fiddle.clone();
    if let Some(tool) = &mut spent.item_on_target {
        tool.reusable = false;
    }
    assert!(!plays_in_area(&spent));
    let mut portal = fiddle.clone();
    portal.teleport = fiddle.selector.position;
    assert!(!plays_in_area(&portal));
    Ok(())
}

#[test]
fn a_step_pays_one_item_that_its_own_track_ends() -> Result<(), String> {
    // Crystal movements_elemental_portals.lua:138-144.
    let mut map = row("ancient-map", "step_in", Value::Null)?;
    assert!(!pays_one_step(&map));
    map.effects.item_reward = Some(
        serde_json::from_value(json!({"item": "oteryn:item.tibia.i28908", "count": 1}))
            .map_err(|error| error.to_string())?,
    );
    assert!(pays_one_step(&map));
    // Without its row the form stays closed.
    assert!(!map.has_fenced_step_reward());
    let mut endless = map.clone();
    endless.storage[0].set = 5;
    assert!(!pays_one_step(&endless));
    let mut used = map;
    used.trigger = Trigger::Use;
    assert!(!pays_one_step(&used));
    Ok(())
}

#[test]
fn the_two_forms_have_their_names() -> Result<(), serde_json::Error> {
    assert_eq!(
        serde_json::from_str::<Form>("\"area_tool\"")?,
        Form::AreaTool
    );
    assert_eq!(
        serde_json::from_str::<Form>("\"step_reward\"")?,
        Form::StepReward
    );
    Ok(())
}
