//! M33: identical STEP selectors may be disambiguated only by exclusive personal phases.
use super::*;

#[test]
fn m33_disjoint_step_phases_share_one_native_selector() -> Result<(), String> {
    let mut first = load()?
        .into_iter()
        .find(|c| c.key.ends_with("/behemoth"))
        .ok_or("template")?;
    first.trigger = Trigger::StepIn;
    first.selector.unique = None;
    first.selector.action = None;
    first.selector.position = Some(Position {
        x: 32627,
        y: 32076,
        floor: -7,
    });
    first.selector.appearance = Some(231);
    first.storage = vec![Storage {
        add: None,
        read_only: false,
        set_if: None,
        track: "oteryn:quest-progress/m33/phase".into(),
        minimum: 0,
        maximum: 0,
        set: 0,
        preserve: true,
        increment: false,
        at_least: false,
    }];
    let mut second = first.clone();
    second.key.push_str("-later-phase");
    second.storage[0].minimum = 5;
    second.storage[0].maximum = 5;
    validate_registry(&[first.clone(), second.clone()])?;
    second.storage[0].minimum = 0;
    assert!(
        validate_registry(&[first, second]).is_err(),
        "overlapping phases remain ambiguous"
    );
    Ok(())
}

#[test]
fn m33_authored_feaster_phases_fit_the_derived_programme_track() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    let track = loaded
        .catalogue()
        .track("oteryn:quest-progress/questpc7/feaster/programme")
        .ok_or("programme")?;
    assert!(track.min <= 0 && track.max >= 5);
    Ok(())
}

/// Crystal data-global/scripts/quests/demon_oak/movements_entrance.lua:22-40: the first entry
/// takes the Holy Icon and opens the stage; a later entry only reads it.
#[test]
fn a_first_entry_that_writes_its_stage_shares_the_step() -> Result<(), String> {
    let later = load()?
        .into_iter()
        .find(|c| c.key == "oteryn:quest-callback/demon-oak/enter")
        .ok_or("entrance")?;
    let at = later
        .storage
        .iter()
        .position(|guard| guard.track.ends_with("/the_demon_oak/progress"))
        .ok_or("stage")?;
    let track = later.storage[at].track.clone();
    let mut first = later.clone();
    first.key = "oteryn:quest-callback/demon-oak/enter-first".into();
    first.storage[at].minimum = -1;
    first.storage[at].maximum = 0;
    first.storage[at].set = 1;
    first.storage[at].at_least = false;
    validate_registry(&[first.clone(), later.clone()])?;
    let book = extend_callbacks(
        QuestStateCatalogue::new("demon-oak", vec![], vec![]).map_err(|e| format!("{e:?}"))?,
        &[first.clone(), later.clone()],
    )?;
    let done = later
        .storage
        .iter()
        .find(|guard| guard.track != track)
        .ok_or("done")?
        .track
        .clone();
    for (stage, expected) in [
        (-1, Some(&first.key)),
        (0, Some(&first.key)),
        (1, Some(&later.key)),
        (2, Some(&later.key)),
        (3, None),
    ] {
        let values = BTreeMap::from([(track.clone(), stage), (done.clone(), 0)]);
        assert_eq!(
            select_storage_phase(&[&first, &later], &values, &book)?.map(|callback| &callback.key),
            expected,
            "stage {stage}"
        );
    }
    first.storage[at].maximum = 1;
    assert!(
        validate_registry(&[first, later]).is_err(),
        "one stage must not answer to both entries"
    );
    Ok(())
}
