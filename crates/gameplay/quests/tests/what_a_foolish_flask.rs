use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, reward_callbacks};

/// Crystal 6ebc58a: the quara ink is the special flask (126), not the vial of
/// elemental water (9149), which decays before it can be handed in.
#[test]
fn what_a_foolish_quest_quara_ink_is_the_special_flask() -> Result<(), String> {
    let loaded =
        load_embedded_quest_state("what-a-foolish").map_err(|error| format!("{error:?}"))?;
    let rewards = reward_callbacks::offered_for(loaded.catalogue())?;
    let find = |key: &str| {
        rewards
            .iter()
            .find(|row| row.key == key)
            .ok_or_else(|| format!("missing {key}"))
    };
    let ink = find("oteryn:quest-reward/foolish-sample-quara_constrictor")?;
    let given = ink.give.as_ref().ok_or("quara ink")?;
    assert_eq!(given.item, "oteryn:item.tibia.i126");
    let report = find("oteryn:quest-reward/foolish-stage-27")?;
    let [taken] = report.take.as_slice() else {
        return Err("one handed-in flask".into());
    };
    assert_eq!(taken.item, "oteryn:item.tibia.i126");
    Ok(())
}
