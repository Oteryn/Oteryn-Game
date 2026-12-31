use super::*;
#[test]
fn eligibility_requires_an_active_trial_and_an_unsaturated_counter() {
    let counter = &COUNTERS[0];
    let mut tracks = BTreeMap::new();
    let unconditional = [
        "oteryn:quest-transition/native-kills/nightmare-teddy",
        "oteryn:quest-transition/native-kills/great-dragon-hunt/dragon",
        "oteryn:quest-transition/native-kills/great-dragon-hunt/dragon_lord",
    ];
    assert_eq!(active(&tracks), unconditional);
    tracks.insert(counter.gate.into(), 1);
    assert!(active(&tracks).contains(&counter.transition));
    tracks.insert(counter.track.into(), counter.maximum);
    assert!(!active(&tracks).contains(&counter.transition));
    tracks.insert(counter.track.into(), -1);
    assert!(!active(&tracks).contains(&counter.transition));
    tracks.insert(counter.track.into(), 0);
    tracks.insert(counter.gate.into(), 2);
    assert_eq!(active(&tracks), unconditional);
    assert!(!tracks_creature("oteryn:creature.rat"));
}
#[test]
fn m18_first_dragon_death_requires_both_trials_and_completes_selected_access_once()
-> Result<(), String> {
    let lowered = crate::quest::loader::load_embedded_quest_state("content-1")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = lowered.catalogue();
    let counter = counter("oteryn:quest-transition/native-kills/first-dragon-selected")
        .ok_or("selected counter")?;
    assert_eq!(
        counter_for(catalogue, counter.transition)
            .ok_or("runtime counter view")?
            .gate_value,
        2
    );
    let transition = catalogue
        .transition(counter.transition)
        .ok_or("selected transition")?;
    assert!(transition.completes);
    let mut stored = BTreeMap::new();
    for value in [0, 1] {
        stored.insert(counter.gate.into(), value);
        assert!(!active(&stored).contains(&counter.transition));
        assert!(catalogue.evaluate(transition, &stored, 0).is_err());
    }
    stored.insert(counter.gate.into(), 2);
    assert!(active(&stored).contains(&counter.transition));
    for change in catalogue
        .evaluate(transition, &stored, 0)
        .map_err(|error| format!("{error:?}"))?
    {
        stored.insert(change.track, change.after);
    }
    assert_eq!(stored.get(counter.track), Some(&1));
    assert_eq!(
        stored.get(counter.completion_track().ok_or("completion track")?),
        Some(&1)
    );
    assert!(!active(&stored).contains(&counter.transition));
    assert!(catalogue.evaluate(transition, &stored, 0).is_err());
    Ok(())
}
#[test]
fn selected_galthen_deaths_require_their_authored_predecessor_and_never_complete_report()
-> Result<(), String> {
    for (stage, prerequisite, creature) in [
        ("s5", "s4", "oteryn:creature.ahau"),
        ("s8", "s7", "oteryn:creature.mitmah_vanguard"),
    ] {
        let key =
            format!("oteryn:quest-transition/chosen-source/adventures_of_galthen_quest/{stage}");
        let counter = counter(&key).ok_or("selected authored death")?;
        assert_eq!(counter.creature, creature);
        assert_eq!(
            counter.gate,
            format!(
                "oteryn:quest-progress/chosen-source/adventures_of_galthen_quest/{prerequisite}"
            )
        );
        assert_eq!(counter.maximum, 1);
        assert_eq!(counter.world_change, None);
        let transition = counter.transition();
        assert!(!transition.completes);
        assert_eq!(transition.effects[0].from, QuestComparison::Eq(1));
        assert_eq!(transition.effects[0].effect, QuestEffectKind::Set(1));
        assert_eq!(transition.effects[1].from, QuestComparison::Lt(1));
        let mut tracks = BTreeMap::new();
        assert!(!active(&tracks).contains(&counter.transition));
        tracks.insert(counter.gate.into(), 0);
        assert!(!active(&tracks).contains(&counter.transition));
        tracks.insert(counter.gate.into(), 1);
        assert!(active(&tracks).contains(&counter.transition));
        tracks.insert(counter.track.into(), 1);
        assert!(!active(&tracks).contains(&counter.transition));
        tracks.insert(counter.track.into(), 0);
        tracks.insert(counter.gate.into(), 2);
        assert!(!active(&tracks).contains(&counter.transition));
    }
    assert!(
        counter("oteryn:quest-transition/chosen-source/adventures_of_galthen_quest/s9").is_none()
    );
    assert!(
        COUNTERS
            .iter()
            .filter(|counter| !counter.authored_stage && !claim::automatic(counter.transition))
            .all(|counter| counter.transition().effects[0].effect == QuestEffectKind::Add(0))
    );
    Ok(())
}
