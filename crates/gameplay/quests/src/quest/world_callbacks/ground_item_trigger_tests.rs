use super::{Trigger, load, parse};

#[test]
fn ground_item_triggers_bind_fourth_seal_and_reject_mixed_authority() -> Result<(), String> {
    let callbacks = load()?;
    let step = callbacks
        .iter()
        .find(|row| row.key.ends_with("banshees-fourth-seal"))
        .ok_or("fourth-seal StepIn")?;
    let add = callbacks
        .iter()
        .find(|row| row.key.ends_with("banshees-fourth-seal-sacrifice"))
        .ok_or("fourth-seal AddItem")?;
    let filter = add.effects.add_item.as_ref().ok_or("ground item filter")?;
    assert_eq!(step.trigger, Trigger::StepIn);
    assert_eq!(add.trigger, Trigger::AddItem);
    assert_eq!(
        step.effects.offering_fluid_subtype,
        Some(filter.fluid_subtype)
    );
    assert_eq!(step.offerings[0].item, filter.item);
    assert_ne!(step.selector.position, add.selector.position);
    assert_eq!(Some(step.offerings[0].position), add.selector.position);
    assert_eq!(step.storage.len(), 2);
    assert_eq!(filter.magic.len(), 4);
    assert!(!add.requires_durable_commit());

    for (callback, field, value) in [
        (step, "trigger", serde_json::json!("use")),
        (step, "requires_world_admission", serde_json::json!(false)),
        (add, "storage", serde_json::json!(step.storage)),
        (add, "teleport", serde_json::json!(step.teleport)),
    ] {
        let mut bad = serde_json::to_value(callback).map_err(|e| e.to_string())?;
        bad[field] = value;
        assert!(parse(&serde_json::json!({"schema": 1, "callbacks": [bad]}).to_string()).is_err());
    }
    Ok(())
}
