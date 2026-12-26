use super::*;

#[test]
fn rottin_nets_occurrence_plan_matches_the_catalogued_effects() -> Result<(), String> {
    use super::super::reward_callbacks::{durable_plan, load};

    let loaded = super::super::loader::load_embedded_quest_state("rottin-net-test")
        .map_err(|err| format!("{err:?}"))?;
    let replacement = "oteryn:quest-reward/rottin-wood/replace-nets";
    let counter = "oteryn:quest-progress/rottin-wood/net-replacements";
    let track = loaded
        .catalogue()
        .track(counter)
        .ok_or("replacement count")?;
    assert_eq!(
        (track.initial, track.min, track.max),
        (0, 0, 1_000_000_000_000)
    );
    let callback = load()?
        .into_iter()
        .find(|callback| callback.key == replacement)
        .ok_or("replacement callback")?;
    let plan = durable_plan(&callback)?;
    assert_eq!(
        plan["state_ops"][0]["effect"],
        serde_json::json!({"kind": "add", "value": 0})
    );
    assert_eq!(
        plan["state_ops"][1],
        serde_json::json!({
            "track": counter,
            "from": {"kind": "between", "minimum": 0, "maximum": track.max - 1},
            "effect": {"kind": "add", "value": 1}
        })
    );
    Ok(())
}

#[test]
fn rottin_wall_bindings_are_registered_and_bounded() -> Result<(), String> {
    let expected = callbacks();
    super::super::world_callbacks::validate_callbacks(&expected)?;
    let published = super::super::world_callbacks::load()?;
    assert!(expected.iter().all(|callback| published.contains(callback)));
    let loaded = super::super::loader::load_embedded_quest_state("rottin-wall-test")
        .map_err(|err| format!("{err:?}"))?;
    let catalogue = loaded.catalogue();
    assert_eq!(
        catalogue
            .track(super::super::classic_talk::ROTTIN_WALLCOUNT)
            .ok_or("wall counter")?
            .max,
        6
    );
    assert!(
        expected
            .iter()
            .all(|callback| catalogue.transition(&callback.key).is_some())
    );
    let reset = catalogue
        .transition("oteryn:quest-transition/classic/rottin-wood/start-disrepair")
        .ok_or("wall counter reset")?;
    let resolved = super::super::world_callbacks::load_for(catalogue)?;
    let validate = |transition| {
        super::super::admission_binding::validate_resolved_world(
            catalogue, transition, false, &resolved,
        )
    };
    validate(reset)?;
    // Captured by running the existing NPC case with the base catalogue.
    let prior = [
        213, 240, 38, 86, 164, 115, 74, 12, 93, 92, 21, 227, 246, 158, 57, 59, 158, 103, 133, 26,
        221, 105, 16, 177, 56, 211, 145, 223, 48, 215, 141, 56,
    ];
    assert_eq!(
        super::super::npc_rules::legacy_defaults(catalogue, QUEST, &prior)
            .and_then(|defaults| defaults.get(super::super::classic_talk::ROTTIN_WALLCOUNT)),
        Some(&0),
    );
    let mut alias = reset.clone();
    alias.key.push_str("-alias");
    assert!(validate(&alias).is_err());
    Ok(())
}
