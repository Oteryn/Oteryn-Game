use super::*;

#[test]
fn hero_shared_trials_load_and_have_distinct_reachable_quorums() -> Result<(), String> {
    let callbacks = super::super::load()?;
    let mut entries = 0;
    for callback in &callbacks {
        let Some(SharedTrial::Entry { group, trial }) = &callback.effects.shared_trial else {
            continue;
        };
        entries += 1;
        let machines: BTreeSet<_> = callbacks
            .iter()
            .filter_map(|candidate| match &candidate.effects.shared_trial {
                Some(SharedTrial::Machine { group: owner, .. }) if owner == group => {
                    candidate.selector.position
                }
                _ => None,
            })
            .collect();
        assert_eq!(machines.len(), usize::from(trial.quorum));
        assert_eq!(
            callbacks
                .iter()
                .filter(|candidate| matches!(
                    &candidate.effects.shared_trial,
                    Some(SharedTrial::Exit { group: owner }) if owner == group
                ))
                .count(),
            1
        );
        let mut bad = callback.clone();
        let Some(SharedTrial::Entry { trial, .. }) = &mut bad.effects.shared_trial else {
            return Err("entry clone changed type".into());
        };
        trial.quorum = 0;
        assert!(super::super::validate_callbacks(&[bad]).is_err());
    }
    assert_eq!(entries, 4);
    Ok(())
}

#[test]
fn hero_shared_trials_preserve_published_progress() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let quest = "oteryn:quest.hero_of_rathleton_quest";
    let previous = crate::quest::published_quest_pins::hash(
        b"a124f146976b28bfedba9bf73d43e425fed9267ba60e7c23a523faba0bd11b38",
    );
    assert!(
        crate::quest::npc_rules::legacy_defaults(catalogue, quest, &previous).is_some(),
        "Hero of Rathleton predecessor for active pin {:02x?}",
        catalogue.definition_hash(quest),
    );
    let callbacks = super::super::load_for(catalogue)?;
    assert!(
        callbacks
            .iter()
            .any(|row| row.key == "oteryn:quest-callback/hero-shared-reward")
    );
    assert!(
        callbacks
            .iter()
            .any(|row| row.key == "oteryn:quest-callback/hero-shared-deep-entry")
    );
    Ok(())
}
