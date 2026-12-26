use super::*;
#[test]
fn dreamer_shared_fire_bug_has_no_personal_progress() -> Result<(), String> {
    let callbacks = callbacks();
    super::super::world_callbacks::validate_callbacks(&callbacks)?;
    assert!(
        callbacks
            .iter()
            .all(|callback| !callback.has_personal_state())
    );
    let transition = super::super::world_callbacks::primary_transition(&callbacks[0])?;
    assert!(transition.effects.is_empty());
    super::super::QuestStateCatalogue::new("dreamer-fire-bug", vec![], vec![transition])
        .map_err(|error| format!("{error:?}"))?;
    Ok(())
}
#[test]
fn dreamer_fire_bug_bindings_are_closed_and_registered() -> Result<(), String> {
    let authored = callbacks();
    let loaded = super::super::world_callbacks::load()?;
    assert!(authored.iter().all(|callback| loaded.contains(callback)));
    assert!(authored[0].requires_durable_commit());
    for mutation in 0..4 {
        let mut bad = authored[0].clone();
        match mutation {
            0 => bad.selector.native.as_mut().ok_or("native source")?.ordinal += 1,
            1 => bad.item_on_target.as_mut().ok_or("tool")?.reusable = false,
            2 => bad.effects.reset_after_ms = Some(1),
            _ => bad.storage.push(super::super::world_callbacks::Storage {
                set_if: None,
                add: None,
                read_only: false,
                track: "oteryn:quest-progress/fixture".into(),
                minimum: 0,
                maximum: 0,
                set: 1,
                preserve: false,
                increment: false,
                at_least: false,
            }),
        }
        assert!(super::super::world_callbacks::validate_callbacks(&[bad]).is_err());
    }
    let mut forged = super::super::world_callbacks::primary_transition(&authored[0])?;
    forged.key = "oteryn:quest-callback/fixture-empty".into();
    assert!(super::super::QuestStateCatalogue::new("fixture", vec![], vec![forged]).is_err());
    Ok(())
}
