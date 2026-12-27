//! Which gates a document may hold.
use super::{CallbackGate, FightPart, check_callers};
use crate::quest::world_callbacks::{ActorKind, Trigger, load};
use serde_json::{Value, json};

fn gate(mut row: Value) -> Result<CallbackGate, String> {
    let name = json!("oteryn:quest-callback/test/chalk");
    row["callback"] = name;
    row["sources"] = json!(["fixture"]);
    let row: CallbackGate = serde_json::from_value(row).map_err(|error| error.to_string())?;
    row.check().map(|()| row)
}

#[test]
fn a_gate_needs_a_time_or_a_fight() -> Result<(), String> {
    // Crystal actions_entrance.lua:9-12: the minutes 45 to 14 of the real hour.
    let night = gate(json!({"world_time": {"from": 1080, "to": 360}}))?;
    assert!(night.world_time.is_some() && night.fight.is_none());
    let desk = gate(json!({"fight": "library_desk", "message": "Not now."}))?;
    assert_eq!(desk.fight, Some(FightPart::LibraryDesk));
    assert!(gate(json!({})).is_err());
    assert!(gate(json!({"message": "Not now."})).is_err());
    assert!(gate(json!({"world_time": {"from": 360, "to": 360}})).is_err());
    assert!(gate(json!({"world_time": {"from": 0, "to": 1440}})).is_err());
    assert!(gate(json!({"fight": "library_desk", "message": " "})).is_err());
    Ok(())
}

#[test]
fn only_a_use_of_a_player_has_a_gate() -> Result<(), String> {
    let gates = [gate(json!({"fight": "library_desk"}))?];
    let mut callback = load()?
        .into_iter()
        .find(|callback| {
            callback.trigger == Trigger::Use && callback.actor_kind == ActorKind::Player
        })
        .ok_or("callback")?;
    callback.key = gates[0].callback.into();
    check_callers(&gates, std::slice::from_ref(&callback))?;
    callback.trigger = Trigger::StepIn;
    assert!(check_callers(&gates, &[callback]).is_err());
    Ok(())
}
