use super::*;

#[test]
fn exact_origins_and_one_shot_counter_bounds() -> Result<(), String> {
    let goal = load()?
        .iter()
        .find(|g| g.counter == "oteryn:quest-progress/elvenbane/native-defenders/dragon")
        .ok_or("goal")?;
    assert!(goal.matches("oteryn:creature.dragon", 32590, 31645, 5));
    for (creature, x, y, floor) in [
        ("oteryn:creature.dragon_lord", 32590, 31645, 5),
        ("oteryn:creature.dragon", 32589, 31645, 5),
        ("oteryn:creature.dragon", 32590, 31645, 4),
    ] {
        assert!(!goal.matches(creature, x, y, floor));
    }
    let mut tracks = BTreeMap::new();
    assert!(!goal.active(&tracks));
    tracks.insert(goal.phase.clone(), 0);
    assert!(goal.active(&tracks));
    tracks.insert(goal.counter.clone(), i64::from(goal.count));
    assert!(!goal.active(&tracks));
    tracks.insert(goal.counter.clone(), 0);
    tracks.insert(goal.phase.clone(), 1);
    assert!(!goal.active(&tracks));
    Ok(())
}

#[test]
fn loaded_counter_rejects_foreign_writes_and_reopened_runs() -> Result<(), String> {
    let lowered = super::super::loader::load_embedded_quest_state("content-1")
        .map_err(|e| format!("{e:?}"))?;
    let goal = load()?
        .iter()
        .find(|g| g.counter == "oteryn:quest-progress/elvenbane/native-defenders/dragon")
        .ok_or("goal")?;
    validate_closed(lowered.catalogue())?;
    let goals = load()?;
    let marker = lowered
        .catalogue()
        .transitions
        .values()
        .find(|t| {
            t.key.starts_with("oteryn:quest-reward-rule/")
                && t.effects
                    .iter()
                    .any(|effect| goals.iter().any(|goal| goal.phase == effect.track))
        })
        .ok_or("native goal reward contract marker")?;
    assert_eq!(
        lowered.catalogue().evaluate(marker, &BTreeMap::new(), 0),
        Err(super::super::QuestRefusal::NotSupported)
    );
    let mut forged = lowered.catalogue().clone();
    let mut writer = marker.clone();
    writer.effects[0].from = QuestComparison::Between(-1, -1);
    writer.effects[0].effect = QuestEffectKind::Set(0);
    forged.transitions.insert(writer.key.clone(), writer);
    assert!(validate_closed(&forged).is_err());
    for track in [&goal.phase, &goal.counter] {
        let mut catalogue = lowered.catalogue().clone();
        let marker = QuestTransition {
            world_change: None,
            key: "oteryn:quest-transition/fixture-native-goal-marker".into(),
            quest: goal.quest.clone(),
            effects: vec![QuestEffect {
                track: track.clone(),
                from: QuestComparison::Any,
                effect: QuestEffectKind::Computed,
            }],
            completes: false,
            experience: None,
        };
        catalogue
            .transitions
            .insert(marker.key.clone(), marker.clone());
        validate_closed(&catalogue)?;
        assert!(matches!(
            catalogue.evaluate(&marker, &BTreeMap::new(), 0),
            Err(super::super::QuestRefusal::NotSupported)
        ));
    }
    for (track, from, effect) in [
        (&goal.phase, QuestComparison::Eq(1), QuestEffectKind::Set(0)),
        (
            &goal.phase,
            QuestComparison::Eq(1),
            QuestEffectKind::SetWithBinding {
                value: 0,
                binding: [1; 32],
            },
        ),
        (
            &goal.counter,
            QuestComparison::Any,
            QuestEffectKind::Set(i64::from(goal.count)),
        ),
    ] {
        let mut catalogue = lowered.catalogue().clone();
        let key = "oteryn:quest-transition/fixture-forbidden-native-goal".to_string();
        catalogue.transitions.insert(
            key.clone(),
            QuestTransition {
                world_change: None,
                key,
                quest: goal.quest.clone(),
                effects: vec![QuestEffect {
                    track: track.clone(),
                    from,
                    effect,
                }],
                completes: false,
                experience: None,
            },
        );
        assert!(validate_closed(&catalogue).is_err());
    }
    Ok(())
}
