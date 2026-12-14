use super::*;

#[test]
fn quest_condition_owner_applies_condition() -> Result<(), serde_json::Error> {
    let _: CallbackEffects = serde_json::from_value(serde_json::json!({
        "condition": {"apply": {"Outfit": {"duration_ms": 2000, "look_type": 33}}}
    }))?;
    Ok(())
}

#[test]
fn quest_creature_removal_owner_removes() -> Result<(), serde_json::Error> {
    let _: CallbackEffects = serde_json::from_value(serde_json::json!({
        "creature_removal": {
            "minimum": {"x": 32417, "y": 32507, "floor": -7},
            "maximum": {"x": 32461, "y": 32539, "floor": -7}
        }
    }))?;
    Ok(())
}
