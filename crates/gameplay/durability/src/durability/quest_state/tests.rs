use super::*;

#[test]
fn quest_door_storage_uses_the_durable_track_and_absence_is_minus_one() {
    let mut copy = QuestStateCopy::default();
    assert!(!copy.meets_door_storage(4500));
    copy.tracks
        .insert("oteryn:quest-progress/storage/4500".into(), -1);
    assert!(!copy.meets_door_storage(4500));
    copy.tracks
        .insert("oteryn:quest-progress/storage/4500".into(), 0);
    assert!(copy.meets_door_storage(4500));
}

#[test]
fn m06q_quest_door_resolves_the_named_durable_quest_track() {
    let mut copy = QuestStateCopy::default();
    let track = "oteryn:quest-progress/quest/u7_2/the_queen_of_the_banshees/banshee_door";
    assert!(!copy.meets_door_storage(10089));
    copy.tracks.insert(track.into(), -1);
    assert!(!copy.meets_door_storage(10089));
    copy.tracks.insert(track.into(), 0);
    assert!(copy.meets_door_storage(10089));
}

#[test]
fn jimmy_door_requires_the_earned_top_of_the_city_stage_and_pursuit() {
    use oteryn_gameplay_quests::quest::top_of_the_city::{
        JIMMY_DOOR_ACTION as ACTION, PURSUIT, PURSUIT_COMPLETE, STAGE,
    };

    let mut copy = QuestStateCopy::default();
    copy.tracks
        .insert(format!("oteryn:quest-progress/storage/{ACTION}"), 1);
    assert!(!copy.meets_door_storage(ACTION));
    copy.tracks.insert(STAGE.into(), 0);
    assert!(!copy.meets_door_storage(ACTION));
    copy.tracks.insert(STAGE.into(), 1);
    assert!(
        !copy.meets_door_storage(ACTION),
        "accepting the quest is insufficient"
    );
    copy.tracks.insert(PURSUIT.into(), PURSUIT_COMPLETE + 1);
    assert!(
        !copy.meets_door_storage(ACTION),
        "the player lost the trail"
    );
    copy.tracks.insert(PURSUIT.into(), PURSUIT_COMPLETE);
    assert!(
        copy.meets_door_storage(ACTION),
        "the player followed the trail"
    );
    copy.tracks.remove(PURSUIT);
    for stage in 2..=5 {
        copy.tracks.insert(STAGE.into(), stage);
        assert!(copy.meets_door_storage(ACTION), "existing stage {stage}");
    }
}

fn id(tag: u8) -> [u8; 16] {
    [tag, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]
}

fn command(tag: u8, command_id: u64) -> CommandRef {
    CommandRef::new(
        GameSessionId::decode(&id(tag)).expect("session"),
        CommandId::new(command_id).expect("command"),
    )
}

fn request(cause: QuestCause, key: &str) -> QuestTransitionRequest {
    QuestTransitionRequest {
        transition_key: key.into(),
        cause,
    }
}

#[test]
fn authored_area_kill_requires_matching_victim_cell_at_the_writer()
-> std::result::Result<(), String> {
    use super::native_kills::{NativeDeathSource, NativeQuestDeath};
    use oteryn_gameplay_quests::quest::{loader, native_kills};

    let loaded = loader::load_embedded_quest_state("area-writer-test")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let transition = "oteryn:quest-transition/native-kills/qn5-grimvale-werewolves";
    let counter = native_kills::counter_for(catalogue, transition).ok_or("area counter")?;
    let source = Arc::new(crate::foundation::PartySnapshot {
        world: id(1),
        character: id(2),
        party_id: None,
        revision: None,
        leader: None,
        shared_xp_enabled: false,
        members: Vec::new(),
        observed_database_micros: 1_000_000,
    });
    let request = request(
        QuestCause::CreatureDeath(
            ExperienceRewardOccurrence::from_bytes(id(3)).map_err(|error| format!("{error:?}"))?,
        ),
        transition,
    );
    let mut death = NativeQuestDeath {
        transition: transition.into(),
        creature: counter.creature.into(),
        observed_revision: 10,
        definition_hash: Some(
            catalogue
                .definition_hash(counter.quest)
                .ok_or("quest hash")?,
        ),
        source: NativeDeathSource::Party(Arc::clone(&source)),
    };
    assert!(!death.valid(&request, catalogue), "missing victim cell");
    for (position, expected) in [
        ((33385, 31532, -10), true),
        ((33492, 31619, -11), true),
        ((33384, 31532, -10), false),
        ((33385, 31532, -9), false),
    ] {
        death.source = NativeDeathSource::PositionedParty {
            source: Arc::clone(&source),
            position,
            hunt_at: None,
            spawn_cohort: None,
            reset_spawn: None,
        };
        assert_eq!(death.valid(&request, catalogue), expected, "{position:?}");
    }
    Ok(())
}

#[test]
fn the_quest_state_api_is_linked() {
    // Standalone durability suites path-load this module without quest cases.
    let _ = DurabilityRoot::commit_character_quest_transition;
    let _ = DurabilityRoot::reconcile_character_quest_transition;
    let _ = DurabilityRoot::read_character_quest_state;
    let _ = oteryn_gameplay_quests::quest::QuestStateCatalogue::track;
    let _ = admit_character_quest_state::<grizzly::NoGrizzlyPremium>;
    let _ = request_pending_obligations::<grizzly::NoGrizzlyPremium>;
    let _ = request_pending_quest_experience::<2>;
    let _ = QuestStateCopy::xp_obligations;
    let _ = |award: QuestTransitionAward| (award.transition, award.experience);
}

#[test]
fn only_a_refresh_that_may_follow_a_consume_reads_makeshift_receipts()
-> std::result::Result<(), String> {
    use oteryn_gameplay_quests::quest::loader;
    use oteryn_gameplay_quests::quest::reward_callbacks::{
        MAKESHIFT_BASE_USE, MAKESHIFT_FINAL_USE, MAKESHIFT_QUALIFICATION,
    };

    let loaded = loader::load_embedded_quest_state("makeshift-recovery-gate")
        .map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    assert!(catalogue.transition(MAKESHIFT_BASE_USE).is_some());
    assert!(catalogue.transition(MAKESHIFT_FINAL_USE).is_some());
    let mut copy = QuestStateCopy::default();
    // A refresh after any other action (the common path) never reads the consume receipts,
    // whatever the cursor; admission, the retry cadence and a Makeshift use read them only
    // while a transition is still owed.
    assert!(!makeshift_recovery_due(false, catalogue, &copy));
    assert!(makeshift_recovery_due(true, catalogue, &copy));
    for (qualification, owed) in [(0, true), (1, true), (2, true), (3, false), (4, false)] {
        copy.tracks
            .insert(MAKESHIFT_QUALIFICATION.into(), qualification);
        assert!(
            !makeshift_recovery_due(false, catalogue, &copy),
            "{qualification}"
        );
        assert_eq!(
            makeshift_recovery_due(true, catalogue, &copy),
            owed,
            "{qualification}"
        );
    }
    Ok(())
}

#[test]
fn the_binding_covers_the_request_only() {
    let character = CharacterId::from_bytes(id(1)).expect("character");
    let base = request(QuestCause::Command(command(2, 7)), "oteryn:t/1");
    let binding = request_binding(character, &base);
    assert_eq!(binding[0], 1);
    assert!(
        binding.len() <= oteryn_gameplay_quests::quest::QUESTSTATE0_RL_04,
        "RL-04"
    );
    assert_eq!(binding, request_binding(character, &base.clone()));
    let death = ExperienceRewardOccurrence::from_bytes(id(2)).expect("occurrence");
    for changed in [
        request(QuestCause::Use(command(2, 7)), "oteryn:t/1"),
        request(QuestCause::Step(command(2, 7)), "oteryn:t/1"),
        request(QuestCause::ClaimObligation(command(2, 7)), "oteryn:t/1"),
        request(QuestCause::CreatureDeath(death), "oteryn:t/1"),
        request(
            QuestCause::ServerTimer(
                server_timer::QuestTimerOccurrence::from_bytes(id(2)).expect("timer"),
            ),
            "oteryn:t/1",
        ),
        request(QuestCause::Command(command(2, 8)), "oteryn:t/1"),
        request(QuestCause::Command(command(3, 7)), "oteryn:t/1"),
        request(QuestCause::Command(command(2, 7)), "oteryn:t/2"),
    ] {
        assert_ne!(request_binding(character, &changed), binding, "{changed:?}");
    }
    let other = CharacterId::from_bytes(id(9)).expect("character");
    assert_ne!(request_binding(other, &base), binding);
}

#[test]
fn a_cause_round_trips_through_its_stored_shape() {
    let death = ExperienceRewardOccurrence::from_bytes(id(4)).expect("occurrence");
    for cause in [
        QuestCause::Command(command(2, 7)),
        QuestCause::Use(command(2, u64::MAX)),
        QuestCause::Step(command(2, u64::MAX)),
        QuestCause::ClaimObligation(command(3, 1)),
        QuestCause::CreatureDeath(death),
        QuestCause::ServerTimer(
            server_timer::QuestTimerOccurrence::from_bytes(id(4)).expect("timer"),
        ),
    ] {
        let (stored_id, ordinal) = cause.key();
        assert_eq!(
            QuestCause::stored(cause.kind(), stored_id, ordinal).expect("stored"),
            cause
        );
    }
    assert!(QuestCause::stored("command", id(2), 0).is_err());
    assert!(QuestCause::stored("creature_death", id(2), 1).is_err());
    assert!(QuestCause::stored("server_timer", id(2), 1).is_err());
    assert!(QuestCause::stored("npc", id(2), 1).is_err());
}

#[test]
fn the_copy_applies_receipts_and_settles_obligations() {
    let claim = command(5, 1);
    let mut copy = QuestStateCopy {
        obligations: vec![QuestObligationRecord {
            claim,
            transition_key: "oteryn:t/1".into(),
            waiting_migration: false,
        }],
        ..QuestStateCopy::default()
    };
    assert_eq!(copy.pending_obligations().count(), 1);
    let committed = CommittedQuestTransition {
        hoard_reward: None,
        reward_roll: None,
        character_id: CharacterId::from_bytes(id(1)).expect("character"),
        cause: QuestCause::ClaimObligation(claim),
        transition_key: "oteryn:t/1".into(),
        quest_key: "oteryn:quest/q".into(),
        original_character_revision: CharacterRevision::new(1).expect("revision"),
        committed_character_revision: CharacterRevision::new(2).expect("revision"),
        pinned_content_revision: "content-1".into(),
        definition_hash: [7; 32],
        completes: true,
        changes: vec![QuestTrackChange {
            track: "oteryn:quest-progress/q".into(),
            before: 0,
            after: 3,
        }],
        experience: None,
    };
    assert!(copy.apply(&committed), "within RL-08");
    assert_eq!(copy.tracks().get("oteryn:quest-progress/q"), Some(&3));
    assert!(copy.states()["oteryn:quest/q"].completed);
    assert!(copy.obligations().is_empty(), "the receipt consumed it");

    copy.obligations.push(QuestObligationRecord {
        claim,
        transition_key: "oteryn:t/1".into(),
        waiting_migration: false,
    });
    copy.settle_obligation(
        claim,
        &QuestTransitionOutcome::Refused(QuestRefusal::RevisionMismatch),
    );
    assert_eq!(copy.obligations().len(), 1);
    assert_eq!(copy.pending_obligations().count(), 0, "not retried");
    copy.settle_obligation(claim, &QuestTransitionOutcome::ObligationClosed);
    assert!(copy.obligations().is_empty());

    let mut full = QuestStateCopy::default();
    for index in 0..QUESTSTATE0_RL_08_TRACKS {
        full.tracks.insert(format!("oteryn:t/{index}"), 0);
    }
    assert!(!full.apply(&committed), "over RL-08");
}

#[test]
fn monk_copy_derives_count_once_and_reserves_projection_capacity_atomically() {
    use oteryn_gameplay_quests::quest::monk_shrines::{COUNT_TRACK, FLAG_PREFIX};
    let committed = CommittedQuestTransition {
        hoard_reward: None,
        reward_roll: None,
        character_id: CharacterId::from_bytes(id(1)).expect("character"),
        cause: QuestCause::Use(command(5, 1)),
        transition_key: "oteryn:quest-callback/monk-guidance".into(),
        quest_key: "oteryn:quest.the_way_of_the_monk_quest".into(),
        original_character_revision: CharacterRevision::new(1).expect("revision"),
        committed_character_revision: CharacterRevision::new(2).expect("revision"),
        pinned_content_revision: "content-1".into(),
        definition_hash: [7; 32],
        completes: false,
        changes: vec![QuestTrackChange {
            track: format!("{FLAG_PREFIX}guidance"),
            before: 0,
            after: 1,
        }],
        experience: None,
    };
    let mut copy = QuestStateCopy::default();
    for index in 0..QUESTSTATE0_RL_08_TRACKS - 1 {
        copy.tracks.insert(format!("oteryn:t/{index}"), 0);
    }
    let before = copy.clone();
    assert!(!copy.apply(&committed));
    assert_eq!(
        copy, before,
        "a refused copy update cannot partially add a flag"
    );
    copy.tracks.remove("oteryn:t/0");
    assert!(copy.apply(&committed));
    assert_eq!(copy.tracks().len(), QUESTSTATE0_RL_08_TRACKS);
    assert_eq!(copy.tracks().get(COUNT_TRACK), Some(&1));
    assert!(copy.apply(&committed));
    assert_eq!(copy.tracks().get(COUNT_TRACK), Some(&1));
}

#[test]
fn declared_initials_guide_callbacks_without_opening_unearned_storage_doors() {
    use oteryn_gameplay_quests::quest::QuestTrack;
    let key = "oteryn:quest-progress/storage/4500";
    let catalogue = QuestStateCatalogue::new(
        "content-1",
        vec![QuestTrack {
            key: key.into(),
            quest: "oteryn:quest/initials".into(),
            initial: 0,
            min: -1,
            max: 1,
        }],
        vec![],
    )
    .expect("catalogue");
    let mut copy = QuestStateCopy::default();
    assert!(copy.project_declared_initials(&catalogue));
    assert_eq!(copy.tracks().get(key), Some(&0));
    assert!(
        !copy.meets_door_storage(4500),
        "virtual progress is not earned storage"
    );
    assert!(copy.project_declared_initials(&catalogue));
    let committed = CommittedQuestTransition {
        hoard_reward: None,
        reward_roll: None,
        character_id: CharacterId::from_bytes(id(1)).expect("character"),
        cause: QuestCause::Command(command(5, 1)),
        transition_key: "oteryn:t/initials".into(),
        quest_key: "oteryn:quest/initials".into(),
        original_character_revision: CharacterRevision::new(1).expect("revision"),
        committed_character_revision: CharacterRevision::new(2).expect("revision"),
        pinned_content_revision: "content-1".into(),
        definition_hash: [7; 32],
        completes: false,
        changes: vec![QuestTrackChange {
            track: key.into(),
            before: 0,
            after: 0,
        }],
        experience: None,
    };
    assert!(copy.apply(&committed));
    assert!(
        copy.meets_door_storage(4500),
        "a committed zero row has source door semantics"
    );
}

#[test]
fn admission_defaults_preserve_stored_progress_and_refuse_overflow_atomically() {
    use oteryn_gameplay_quests::quest::QuestTrack;
    let key = "oteryn:quest-progress/storage/4500";
    let catalogue = QuestStateCatalogue::new(
        "content-1",
        vec![QuestTrack {
            key: key.into(),
            quest: "oteryn:quest/initials".into(),
            initial: 0,
            min: -1,
            max: 1,
        }],
        vec![],
    )
    .expect("catalogue");
    let mut copy = QuestStateCopy::default();
    copy.tracks.insert(key.into(), 1);
    assert!(copy.project_declared_initials(&catalogue));
    assert_eq!(copy.tracks().get(key), Some(&1));
    assert!(copy.meets_door_storage(4500));
    let mut full = QuestStateCopy::default();
    full.tracks
        .extend((0..QUESTSTATE0_RL_08_TRACKS).map(|i| (format!("oteryn:stored/{i}"), 1)));
    let before = full.clone();
    assert!(!full.project_declared_initials(&catalogue));
    assert_eq!(full, before);
}

#[test]
fn evaluation_defaults_do_not_seed_unrelated_live_progress() {
    use oteryn_gameplay_quests::quest::QuestTrack;
    let key = "oteryn:quest-progress/storage/4500";
    let catalogue = QuestStateCatalogue::new(
        "content-1",
        vec![QuestTrack {
            key: key.into(),
            quest: "oteryn:quest/initials".into(),
            initial: 0,
            min: -1,
            max: 1,
        }],
        vec![],
    )
    .expect("catalogue");
    let copy = QuestStateCopy::default();
    let before = copy.clone();
    assert_eq!(
        copy.read_tracks(&catalogue)
            .expect("bounded defaults")
            .get(key),
        Some(&0)
    );
    assert_eq!(copy, before);
    assert!(copy.tracks().is_empty());
    assert!(!copy.meets_door_storage(4500));
}

#[test]
fn the_evaluation_view_is_built_once_and_dropped_by_a_committed_receipt()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    use oteryn_gameplay_quests::quest::QuestTrack;
    let key = "oteryn:quest-progress/storage/4500";
    let catalogue = QuestStateCatalogue::new(
        "content-1",
        vec![QuestTrack {
            key: key.into(),
            quest: "oteryn:quest/initials".into(),
            initial: 0,
            min: -1,
            max: 1,
        }],
        vec![],
    )
    .map_err(|error| format!("{error:?}"))?;
    let mut copy = QuestStateCopy::default();
    let first = copy.read_tracks(&catalogue).ok_or("bounded defaults")?;
    let again = copy.read_tracks(&catalogue).ok_or("bounded defaults")?;
    assert!(
        Arc::ptr_eq(&first, &again),
        "one line's owners share one view"
    );
    let committed = CommittedQuestTransition {
        hoard_reward: None,
        reward_roll: None,
        character_id: CharacterId::from_bytes(id(1)).map_err(|error| format!("{error:?}"))?,
        cause: QuestCause::Command(command(5, 1)),
        transition_key: "oteryn:t/initials".into(),
        quest_key: "oteryn:quest/initials".into(),
        original_character_revision: CharacterRevision::new(1)
            .map_err(|error| format!("{error:?}"))?,
        committed_character_revision: CharacterRevision::new(2)
            .map_err(|error| format!("{error:?}"))?,
        pinned_content_revision: "content-1".into(),
        definition_hash: [7; 32],
        completes: false,
        changes: vec![QuestTrackChange {
            track: key.into(),
            before: 0,
            after: 1,
        }],
        experience: None,
    };
    assert!(copy.apply(&committed));
    assert_eq!(
        copy.read_tracks(&catalogue)
            .ok_or("bounded defaults")?
            .get(key),
        Some(&1)
    );
    assert_eq!(
        first.get(key),
        Some(&0),
        "a view already read stays as it was"
    );
    Ok(())
}

#[test]
fn srx3_rotten_area_source_think_cause_has_its_own_occurrence_namespace() {
    let cause = QuestCause::stored("source_think", id(24), 0)
        .expect("server-owned source think must decode its own immutable occurrence namespace");
    assert_eq!(cause.kind(), "source_think");
    assert_eq!(cause.key(), (id(24), 0));
    let character = CharacterId::from_bytes(id(1)).expect("actual character");
    assert_ne!(
        request_binding(
            character,
            &request(cause, "oteryn:quest-transition/rotten-blood/area-icons/1")
        ),
        request_binding(
            character,
            &request(
                QuestCause::Step(command(24, 1)),
                "oteryn:quest-transition/rotten-blood/area-icons/1"
            )
        ),
        "native onThink is never a fabricated committed movement step"
    );
    assert!(QuestCause::stored("source_think", id(24), 1).is_err());
    assert!(QuestCause::stored("source_think", [0; 16], 0).is_err());
}

#[test]
fn a_nearby_use_credit_is_one_occurrence_per_use_and_row() -> Result<()> {
    let used = SourceStepOccurrence::nearby_use(command(24, 7), "oteryn:quest-callback/pump-4");
    let cause = QuestCause::NearbyUse(used);
    let (id, ordinal) = cause.key();
    assert_eq!((cause.kind(), ordinal), ("nearby_use", 0));
    assert_eq!(QuestCause::stored("nearby_use", id, 0)?, cause);
    assert!(QuestCause::stored("nearby_use", id, 1).is_err());
    assert_eq!(
        used,
        SourceStepOccurrence::nearby_use(command(24, 7), "oteryn:quest-callback/pump-4")
    );
    for other in [
        SourceStepOccurrence::nearby_use(command(24, 8), "oteryn:quest-callback/pump-4"),
        SourceStepOccurrence::nearby_use(command(24, 7), "oteryn:quest-callback/pump-5"),
    ] {
        assert_ne!(used, other);
    }
    Ok(())
}

#[test]
fn srx3_source_step_cause_is_server_owned_and_roundtrips_without_command_ref() {
    let occurrence = SourceStepOccurrence::from_binding_digest([42; 32]);
    let cause = QuestCause::SourceStep(occurrence);
    assert_eq!(cause.kind(), "source_step");
    let (uuid, ordinal) = cause.key();
    assert_eq!(ordinal, 0);
    assert_eq!(
        uuid[6] >> 4,
        8,
        "deterministic data UUID must not pretend to be UUIDv7 wall time"
    );
    assert_eq!(
        QuestCause::stored("source_step", uuid, 0)
            .expect("opaque physical source cause must roundtrip"),
        cause
    );
    assert!(QuestCause::stored("source_step", uuid, 1).is_err());
    assert!(QuestCause::stored("source_step", [0; 16], 0).is_err());
    assert!(
        QuestCause::stored("source_step", id(24), 0).is_err(),
        "a session UUIDv7 cannot impersonate the physical-step namespace"
    );
    assert_ne!(
        SourceStepOccurrence::from_binding_digest([42; 32]),
        SourceStepOccurrence::from_binding_digest([43; 32])
    );
}

#[test]
fn qm55_first_save_restart_receipt_requires_scoped_journal_reload() {
    let quest = "oteryn:quest.qm55_first_restart";
    let mut copy = QuestStateCopy::default();
    let mut receipt = CommittedQuestTransition {
        hoard_reward: None,
        reward_roll: None,
        character_id: CharacterId::from_bytes(id(1)).expect("character"),
        cause: QuestCause::Command(command(2, 1)),
        transition_key:
            oteryn_gameplay_quests::quest::shared_world_progress::save_event_restart_key(quest),
        quest_key: quest.into(),
        original_character_revision: CharacterRevision::new(1).expect("revision"),
        committed_character_revision: CharacterRevision::new(2).expect("revision"),
        pinned_content_revision: "content-1".into(),
        definition_hash: [7; 32],
        completes: false,
        changes: vec![],
        experience: None,
    };
    assert!(!copy.has_save_event_scope());
    assert!(copy.apply(&receipt));
    assert!(
        copy.has_save_event_scope(),
        "the first restart must qualify the cached journal for a durable reload"
    );
    assert!(copy.save_event_scope_needs_refresh(Some(1)));
    assert!(copy.save_event_scope_needs_refresh(Some(2)));
    // A similarly named transition owned by another quest cannot create a profile.
    let mut unrelated = QuestStateCopy::default();
    receipt.quest_key = "oteryn:quest.other".into();
    assert!(unrelated.apply(&receipt));
    assert!(!unrelated.has_save_event_scope());
}
