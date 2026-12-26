use super::*;

const QUEST: &str = "oteryn:quest/test.rats";
const STAGE: &str = "oteryn:quest-progress/test.rats.stage";
const TIMER: &str = "oteryn:quest-progress/test.rats.timer";

fn track(key: &str, initial: i64, min: i64, max: i64) -> QuestTrack {
    QuestTrack {
        key: key.into(),
        quest: QUEST.into(),
        initial,
        min,
        max,
    }
}

fn effect(track: &str, from: QuestComparison, effect: QuestEffectKind) -> QuestEffect {
    QuestEffect {
        track: track.into(),
        from,
        effect,
    }
}

fn transition(key: &str, effects: Vec<QuestEffect>, completes: bool) -> QuestTransition {
    QuestTransition {
        world_change: None,
        key: key.into(),
        quest: QUEST.into(),
        effects,
        completes,
        experience: None,
    }
}

fn catalogue(transitions: Vec<QuestTransition>) -> QuestStateCatalogue {
    QuestStateCatalogue::new(
        "content-1",
        vec![track(STAGE, -1, -1, 10), track(TIMER, 0, 0, i64::MAX)],
        transitions,
    )
    .expect("catalogue")
}

fn run(
    catalogue: &QuestStateCatalogue,
    key: &str,
    stored: &[(&str, i64)],
    now: i64,
) -> Result<Vec<QuestTrackChange>, QuestRefusal> {
    let stored = stored
        .iter()
        .map(|(key, value)| ((*key).to_owned(), *value))
        .collect();
    let transition = catalogue.transition(key).expect("transition");
    catalogue.evaluate(transition, &stored, now)
}

#[test]
fn conditional_set_matches_exact_value_preserves_other_values_and_binds_hash() {
    const KEY: &str = "oteryn:quest-transition/test.conditional-reset";
    let make = |equals| {
        catalogue(vec![transition(
            KEY,
            vec![effect(
                STAGE,
                QuestComparison::Any,
                QuestEffectKind::SetIf { equals, value: 0 },
            )],
            false,
        )])
    };
    let catalogue = make(1);
    for before in [-1, 0, 1, 2] {
        let changes = run(&catalogue, KEY, &[(STAGE, before)], 100).expect("conditional effect");
        assert_eq!(
            changes,
            vec![QuestTrackChange {
                track: STAGE.into(),
                before,
                after: if before == 1 { 0 } else { before },
            }]
        );
    }
    assert_ne!(
        catalogue.definition_hash(QUEST),
        make(2).definition_hash(QUEST)
    );
    for kind in [
        QuestEffectKind::SetIf {
            equals: 11,
            value: 0,
        },
        QuestEffectKind::SetIf {
            equals: 1,
            value: 11,
        },
    ] {
        assert!(
            QuestStateCatalogue::new(
                "content-1",
                vec![track(STAGE, -1, -1, 10)],
                vec![transition(
                    KEY,
                    vec![effect(STAGE, QuestComparison::Any, kind)],
                    false
                )]
            )
            .is_err()
        );
    }
}

#[test]
fn keys_are_oteryn_keys_within_rl_06() {
    assert!(valid_quest_key(STAGE));
    assert!(valid_quest_key(&format!("oteryn:{}", "a".repeat(121))));
    for key in [
        "oteryn:".to_owned(),
        "canary:quest-progress/1".to_owned(),
        "oteryn:bad key".to_owned(),
        format!("oteryn:{}", "a".repeat(122)),
    ] {
        assert!(!valid_quest_key(&key), "{key}");
    }
}

#[test]
fn the_catalogue_refuses_foreign_unknown_duplicate_and_oversized_effects() {
    use QuestCatalogueError as E;
    let set = |track: &str| effect(track, QuestComparison::Any, QuestEffectKind::Set(1));
    let other = QuestTrack {
        quest: "oteryn:quest/test.other".into(),
        ..track("oteryn:quest-progress/other", 0, 0, 1)
    };
    let build = |transition: QuestTransition| {
        QuestStateCatalogue::new(
            "content-1",
            vec![track(STAGE, 0, -1, 10), other.clone()],
            vec![transition],
        )
    };
    assert!(matches!(
        build(transition(
            "oteryn:t/1",
            vec![set("oteryn:quest-progress/other")],
            false
        )),
        Err(E::ForeignTrack(_))
    ));
    assert!(matches!(
        build(transition(
            "oteryn:t/1",
            vec![set("oteryn:quest-progress/none")],
            false
        )),
        Err(E::UnknownTrack(_))
    ));
    assert!(matches!(
        build(transition(
            "oteryn:t/1",
            vec![set(STAGE), set(STAGE)],
            false
        )),
        Err(E::DuplicateEffectTrack(_))
    ));
    assert!(matches!(
        build(transition(
            "oteryn:t/1",
            vec![set(STAGE); QUESTSTATE0_RL_02 + 1],
            false
        )),
        Err(E::TooManyEffects(_))
    ));
    assert!(matches!(
        build(transition(
            "oteryn:t/1",
            vec![effect(
                STAGE,
                QuestComparison::Any,
                QuestEffectKind::Set(11)
            )],
            false
        )),
        Err(E::InvalidEffect(_))
    ));
    assert!(matches!(
        build(transition("oteryn:t/1", vec![], false)),
        Err(E::InvalidEffect(_))
    ));
    assert!(matches!(
        QuestStateCatalogue::new("content-1", vec![track(STAGE, 11, -1, 10)], vec![]),
        Err(E::InvalidBounds(_))
    ));
    assert!(build(transition("oteryn:t/1", vec![], true)).is_ok());
    // QUESTGATE0-RL-05: experience is 1 to 100,000,000; anything else is not admitted.
    let rewarded = |experience| QuestTransition {
        world_change: None,
        experience: Some(experience),
        ..transition("oteryn:t/1", vec![set(STAGE)], false)
    };
    for experience in [1, QUESTGATE0_RL_05] {
        assert!(build(rewarded(experience)).is_ok(), "{experience}");
    }
    for experience in [0, -1, QUESTGATE0_RL_05 + 1, i64::MIN, i64::MAX] {
        assert!(
            matches!(build(rewarded(experience)), Err(E::InvalidExperience(_))),
            "{experience}"
        );
    }
}

#[test]
fn every_comparison_and_effect_kind() {
    let catalogue = catalogue(vec![
        transition(
            "oteryn:t/start",
            vec![
                effect(STAGE, QuestComparison::Eq(-1), QuestEffectKind::Set(1)),
                effect(TIMER, QuestComparison::Any, QuestEffectKind::SetNow),
            ],
            false,
        ),
        transition(
            "oteryn:t/step",
            vec![
                effect(
                    STAGE,
                    QuestComparison::Between(1, 3),
                    QuestEffectKind::Add(2),
                ),
                effect(
                    TIMER,
                    QuestComparison::ElapsedAtLeast(60),
                    QuestEffectKind::SetNow,
                ),
            ],
            true,
        ),
    ]);
    let start = run(&catalogue, "oteryn:t/start", &[], 1_000).expect("start");
    assert_eq!(
        start,
        vec![
            QuestTrackChange {
                track: STAGE.into(),
                before: -1,
                after: 1
            },
            QuestTrackChange {
                track: TIMER.into(),
                before: 0,
                after: 1_000
            },
        ]
    );
    assert_eq!(
        run(&catalogue, "oteryn:t/start", &[(STAGE, 1)], 1_000),
        Err(QuestRefusal::StageMismatch)
    );
    let stored = [(STAGE, 1), (TIMER, 1_000)];
    assert_eq!(
        run(&catalogue, "oteryn:t/step", &stored, 1_059),
        Err(QuestRefusal::StageMismatch),
        "59 seconds have not elapsed"
    );
    assert_eq!(
        run(&catalogue, "oteryn:t/step", &stored, 1_060).expect("elapsed")[0].after,
        3
    );
    assert_eq!(
        run(
            &catalogue,
            "oteryn:t/step",
            &[(STAGE, 9), (TIMER, 0)],
            1_060
        ),
        Err(QuestRefusal::StageMismatch)
    );
    for (comparison, value, holds) in [
        (QuestComparison::Ne(1), 1, false),
        (QuestComparison::Ne(1), 2, true),
        (QuestComparison::Lt(1), 0, true),
        (QuestComparison::Lt(1), 1, false),
        (QuestComparison::Le(1), 1, true),
        (QuestComparison::Gt(1), 1, false),
        (QuestComparison::Gt(1), 2, true),
        (QuestComparison::Ge(1), 1, true),
        (QuestComparison::Ge(1), 0, false),
        (QuestComparison::ElapsedAtLeast(0), i64::MIN, true),
        (QuestComparison::ElapsedAtLeast(i64::MAX), i64::MIN, true),
    ] {
        assert_eq!(comparison.holds(value, 0), holds, "{comparison:?} {value}");
    }
}

#[test]
fn results_stay_in_bounds_and_add_is_checked() {
    let catalogue = catalogue(vec![
        transition(
            "oteryn:t/add",
            vec![effect(STAGE, QuestComparison::Any, QuestEffectKind::Add(5))],
            false,
        ),
        transition(
            "oteryn:t/overflow",
            vec![effect(TIMER, QuestComparison::Any, QuestEffectKind::Add(1))],
            false,
        ),
        transition(
            "oteryn:t/computed",
            vec![
                effect(STAGE, QuestComparison::Eq(7), QuestEffectKind::Set(1)),
                effect(TIMER, QuestComparison::Any, QuestEffectKind::Computed),
            ],
            false,
        ),
        transition(
            "oteryn:t/now",
            vec![effect(STAGE, QuestComparison::Any, QuestEffectKind::SetNow)],
            false,
        ),
    ]);
    assert_eq!(
        run(&catalogue, "oteryn:t/add", &[(STAGE, 5)], 0).expect("at max")[0].after,
        10
    );
    assert_eq!(
        run(&catalogue, "oteryn:t/add", &[(STAGE, 6)], 0),
        Err(QuestRefusal::OutOfRange)
    );
    assert_eq!(
        run(&catalogue, "oteryn:t/overflow", &[(TIMER, i64::MAX)], 0),
        Err(QuestRefusal::OutOfRange)
    );
    assert_eq!(
        run(&catalogue, "oteryn:t/computed", &[], 0),
        Err(QuestRefusal::NotSupported),
        "NOT_SUPPORTED comes before the stage check"
    );
    assert_eq!(
        run(&catalogue, "oteryn:t/now", &[], 1_522_018_605),
        Err(QuestRefusal::OutOfRange)
    );
}

#[test]
fn the_definition_hash_covers_tracks_and_transitions_of_its_quest_only() {
    let base = catalogue(vec![transition(
        "oteryn:t/start",
        vec![effect(
            STAGE,
            QuestComparison::Eq(-1),
            QuestEffectKind::Set(1),
        )],
        false,
    )]);
    let hash = base.definition_hash(QUEST).expect("hash");
    assert_eq!(
        catalogue(vec![transition(
            "oteryn:t/start",
            vec![effect(
                STAGE,
                QuestComparison::Eq(-1),
                QuestEffectKind::Set(1)
            )],
            false,
        )])
        .definition_hash(QUEST),
        Some(hash),
        "deterministic"
    );
    for changed in [
        transition(
            "oteryn:t/start",
            vec![effect(
                STAGE,
                QuestComparison::Eq(0),
                QuestEffectKind::Set(1),
            )],
            false,
        ),
        transition(
            "oteryn:t/start",
            vec![effect(
                STAGE,
                QuestComparison::Eq(-1),
                QuestEffectKind::Set(2),
            )],
            false,
        ),
        transition(
            "oteryn:t/start",
            vec![effect(
                STAGE,
                QuestComparison::Eq(-1),
                QuestEffectKind::Set(1),
            )],
            true,
        ),
        transition(
            "oteryn:t/begin",
            vec![effect(
                STAGE,
                QuestComparison::Eq(-1),
                QuestEffectKind::Set(1),
            )],
            false,
        ),
    ] {
        assert_ne!(catalogue(vec![changed]).definition_hash(QUEST), Some(hash));
    }
    let bounds = QuestStateCatalogue::new(
        "content-1",
        vec![track(STAGE, -1, -1, 11), track(TIMER, 0, 0, i64::MAX)],
        vec![],
    )
    .expect("catalogue");
    assert_ne!(bounds.definition_hash(QUEST), Some(hash));
    // Another quest and another content revision leave this quest's hash unchanged.
    let other = QuestStateCatalogue::new(
        "content-2",
        vec![
            track(STAGE, -1, -1, 10),
            track(TIMER, 0, 0, i64::MAX),
            QuestTrack {
                quest: "oteryn:quest/test.other".into(),
                ..track("oteryn:quest-progress/other", 0, 0, 1)
            },
        ],
        vec![transition(
            "oteryn:t/start",
            vec![effect(
                STAGE,
                QuestComparison::Eq(-1),
                QuestEffectKind::Set(1),
            )],
            false,
        )],
    )
    .expect("catalogue");
    assert_eq!(other.definition_hash(QUEST), Some(hash));
    assert_eq!(other.content_revision(), "content-2");
    // A reward is part of the transition (§6; QUEST-GATE-0 §5.5): adding or changing one
    // changes the hash, so an in-progress Character is refused, never awarded the new amount.
    let rewarded = catalogue(vec![QuestTransition {
        world_change: None,
        experience: Some(500),
        ..transition(
            "oteryn:t/start",
            vec![effect(
                STAGE,
                QuestComparison::Eq(-1),
                QuestEffectKind::Set(1),
            )],
            false,
        )
    }]);
    let rewarded_hash = rewarded.definition_hash(QUEST).expect("hash");
    assert_ne!(rewarded_hash, hash);
    let rewarded_more = catalogue(vec![QuestTransition {
        world_change: None,
        experience: Some(501),
        ..transition(
            "oteryn:t/start",
            vec![effect(
                STAGE,
                QuestComparison::Eq(-1),
                QuestEffectKind::Set(1),
            )],
            false,
        )
    }]);
    assert_ne!(rewarded_more.definition_hash(QUEST), Some(rewarded_hash));
    assert_ne!(rewarded_more.definition_hash(QUEST), Some(hash));
    assert_eq!(
        rewarded
            .transition("oteryn:t/start")
            .and_then(|transition| transition.experience),
        Some(500)
    );
    assert_eq!(QuestRefusal::RevisionMismatch.code(), "REVISION_MISMATCH");
    assert!(QuestStateCatalogue::empty("content-1").is_some());
    assert!(QuestStateCatalogue::empty("bad revision").is_none());
}
#[test]
fn fixture_transition_keeps_full_owner_and_duplicate_validation() -> Result<(), String> {
    let base = catalogue(vec![]);
    let aging = transition(
        "oteryn:quest-transition/test.rats.fixture-age",
        vec![effect(
            TIMER,
            QuestComparison::Any,
            QuestEffectKind::Add(-1801),
        )],
        false,
    );
    let extended = base
        .with_fixture_transition(aging.clone())
        .map_err(|error| format!("{error:?}"))?;
    assert_ne!(extended.definition_hash(QUEST), base.definition_hash(QUEST));
    assert!(matches!(
        extended.with_fixture_transition(aging),
        Err(QuestCatalogueError::DuplicateKey(_))
    ));
    let foreign = QuestTransition {
        world_change: None,
        key: "oteryn:quest-transition/test.rats.foreign".into(),
        quest: "oteryn:quest.other".into(),
        effects: vec![effect(
            TIMER,
            QuestComparison::Any,
            QuestEffectKind::Add(-1801),
        )],
        completes: false,
        experience: None,
    };
    assert!(matches!(
        base.with_fixture_transition(foreign),
        Err(QuestCatalogueError::ForeignTrack(_))
    ));
    Ok(())
}

#[test]
fn held_counterspell_callback_resolves_only_in_fixture_catalogue() -> Result<(), String> {
    let loaded =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let base = loaded.catalogue();
    let callback = world_callbacks::parse(include_str!(
        "../../../../../content/quests/world-callbacks-held/counterspell-step-ins.json"
    ))?
    .into_iter()
    .find(|callback| {
        callback
            .key
            .ends_with("shattered-isles-energy-barrier-32576")
    })
    .ok_or("held Counterspell barrier")?;
    let mut fixture = base.clone();
    fixture.add_fixture_read_only_world_callback(callback.clone())?;
    assert!(world_callbacks::load_for(&fixture)?.contains(&callback));
    assert!(
        world_callbacks::load_for(base)?
            .iter()
            .all(|row| row.key != callback.key)
    );
    Ok(())
}
