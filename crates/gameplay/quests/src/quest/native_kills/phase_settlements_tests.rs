const DRUME: &str = "oteryn:quest-transition/native-kills/drume";

#[test]
fn drume_credit_requires_stage_four_and_the_terminal_encounter() -> Result<(), String> {
    let counter = super::super::counter(DRUME).ok_or("Drume terminal counter")?;
    assert_eq!(counter.gate_bounds(), (4, 4));
    assert_eq!(
        counter.transition().effects[0].effect,
        super::QuestEffectKind::Set(5)
    );
    for stage in 0..=5 {
        let tracks = [(counter.track.to_owned(), stage)].into_iter().collect();
        assert!(!super::super::active(&tracks).contains(&counter.transition));
        assert_eq!(
            super::super::active_encounter(&tracks).contains(&counter.transition),
            stage == 4
        );
    }
    Ok(())
}

#[test]
fn cults_terminal_death_sets_humans_mission_to_two() {
    let counter = super::super::counter("oteryn:quest-transition/native-kills/cults-essence");
    assert!(
        counter.is_some(),
        "Cults terminal settlement is not registered"
    );
    if let Some(counter) = counter {
        let transition = counter.transition();
        assert_eq!(transition.effects.len(), 1);
        assert_eq!(transition.effects[0].effect, super::QuestEffectKind::Set(2));
        assert_eq!(counter.gate_bounds(), (0, 1));
        let mut tracks = std::collections::BTreeMap::new();
        assert!(super::super::active_encounter(&tracks).contains(&counter.transition));
        assert!(!super::super::active(&tracks).contains(&counter.transition));
        tracks.insert(counter.track.into(), 1);
        assert!(super::super::active_encounter(&tracks).contains(&counter.transition));
        assert!(!super::super::active(&tracks).contains(&counter.transition));
        tracks.insert(counter.track.into(), 2);
        assert!(!super::super::active_encounter(&tracks).contains(&counter.transition));
    }
}
