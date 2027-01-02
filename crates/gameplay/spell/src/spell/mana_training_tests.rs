#![allow(clippy::unwrap_used, clippy::panic)]
#[path = "mana_training/tests/first_vocation_vitals_tests.rs"]
mod first_vocation_vitals_tests;
use super::*;
fn formula() -> CompiledTrainingFormula {
    CompiledTrainingFormula::from_profile(
        include_bytes!("../../../../../tools/content-schema/native-gameplay/build-training.json"),
        "actual-content-r1",
    )
    .unwrap()
}
fn occurrence() -> BuildOccurrence {
    BuildOccurrence::from_bytes([0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]).unwrap()
}
fn seed() -> DurableBuildState {
    DurableBuildState::new("druid", (0, 0), [(10, 0); 7]).unwrap()
}
#[test]
fn double_skill_credits_paid_mana_once() {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    let schedule = Schedule::parse(
        r#"{"events":[{"name":"double","startdate":"01/01/2030","enddate":"01/01/2030","ingame":{"skillrate":200}}]}"#,
    )
    .unwrap();
    let _clock = test_clock::set(schedule, 1_893_456_000);
    let formula = formula();
    let live = LiveManaTraining::from_owned_build(&seed());
    let TrainingStage::Live(first) = live
        .prepare_paid_cast(20, 0, &formula, occurrence())
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(first.pending_mana(), 40);
    let TrainingStage::Durable(checkpoint) = first
        .prepare_paid_cast(10, 60_000_000, &formula, occurrence())
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(checkpoint.request.after.magic(), (0, 60));
}
#[test]
fn paid_cast_and_weapon_shot_bank_the_scheduled_magic_gain() {
    use super::super::cast::{CharacterCastFacts, PlayerSpellState};
    use oteryn_gameplay_foundation::scheduled_events::{content_schedule, test_clock};

    const START: i64 = 1_788_508_800; // September 4, 08:00 UTC.
    let formula = formula();
    let mut before = PlayerSpellState::new(
        CharacterCastFacts {
            vocation: super::super::Vocation::Druid,
            level: 10,
            magic_level: 0,
            max_health: 150,
            max_mana: 55,
            max_soul: 100,
        },
        0,
        0,
    )
    .unwrap();
    before.enable_owned_training(&seed(), &formula).unwrap();
    let mut paid = before.clone();
    paid.mana -= 20;
    paid.revision += 1;
    let anchor = paid.payment_anchor_from(&before).unwrap();
    for (instant, expected) in [(START - 1, 20), (START, 40)] {
        let _clock = test_clock::set(content_schedule().clone(), instant);
        let cast = before
            .prepare_paid_training(&paid, &anchor, &formula, occurrence(), 1)
            .unwrap()
            .qualified_preview(&paid)
            .unwrap();
        let shot = before.after_weapon_shot(20, 1).unwrap();
        for after in [cast, shot] {
            assert_eq!(after.vitals().mana, 35);
            assert_eq!(after.training.unwrap().pending_mana(), expected);
        }
    }
}

#[test]
fn a_shot_lands_with_its_mana_and_tries_after_a_newer_training_save() {
    use super::super::cast::{CharacterCastFacts, PlayerSpellState};

    let formula = formula();
    let mut state = PlayerSpellState::new(
        CharacterCastFacts {
            vocation: super::super::Vocation::Druid,
            level: 10,
            magic_level: 0,
            max_health: 150,
            max_mana: 55,
            max_soul: 100,
        },
        0,
        0,
    )
    .unwrap();
    state.enable_owned_training(&seed(), &formula).unwrap();
    // The shot took time 5 and waits for its payment; another hit moves the training to 9.
    state
        .train_skill(SkillFamily::Shielding, 9, &formula, |_| 1)
        .unwrap();
    let mut shot = state.after_weapon_shot(20, 5).unwrap();
    assert_eq!(shot.vitals().mana, 35);
    shot.train_skill(SkillFamily::Distance, 5, &formula, |_| 2)
        .unwrap();
    let training = shot.training.unwrap();
    assert!(training.pending_mana() > 0);
    assert_eq!(training.pending_skills(), [0, 0, 0, 0, 2, 1, 0]);
    assert_eq!(training.last_cast_micros, Some(9));
}

#[test]
fn live_cost_does_not_write_until_advance_or_sixty_second_checkpoint() {
    let f = formula();
    let initial = LiveManaTraining::from_owned_build(&seed());
    let TrainingStage::Live(first) = initial
        .prepare_paid_cast(20, 100, &f, occurrence())
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(first.pending_mana(), 20);
    assert!(matches!(
        first
            .prepare_paid_cast(20, 60_000_099, &f, occurrence())
            .unwrap(),
        TrainingStage::Live(_)
    ));
    let TrainingStage::Durable(checkpoint) = first
        .prepare_paid_cast(20, 60_000_100, &f, occurrence())
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(checkpoint.request.after.magic(), (0, 40));
    assert!(first.prepare_paid_cast(20, 99, &f, occurrence()).is_err());
    let TrainingStage::Durable(advance) = first
        .prepare_paid_cast(1580, 101, &f, occurrence())
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(advance.request.after.magic(), (1, 0));
    assert_eq!(first.pending_mana(), 20);
}
#[test]
fn zero_cost_skips_a_receipt_and_multi_level_advance_is_exact() {
    let f = formula();
    let live = LiveManaTraining::from_owned_build(&seed());
    let TrainingStage::Live(zero) = live.prepare_paid_cast(0, 1, &f, occurrence()).unwrap() else {
        panic!()
    };
    assert_eq!(zero.pending_mana(), 0);
    let TrainingStage::Durable(advance) =
        zero.prepare_paid_cast(3360, 2, &f, occurrence()).unwrap()
    else {
        panic!()
    };
    assert_eq!(advance.request.after.magic(), (2, 0));
}
#[test]
fn skill_tries_bank_on_a_checkpoint_and_a_reached_level_writes_at_once() {
    let f = formula();
    let mut live = LiveManaTraining::from_owned_build(&seed());
    live.record_skill_tries(SkillFamily::Sword, 10, 5).unwrap();
    assert!(
        live.prepare_checkpoint(6, &f, occurrence(), false)
            .unwrap()
            .is_none()
    );
    // The 60 s window from the first try, then a forced (logout) checkpoint.
    let window = live
        .prepare_checkpoint(60_000_005, &f, occurrence(), false)
        .unwrap()
        .unwrap();
    assert_eq!(window.request.after.skills()[2], (10, 10));
    assert_eq!(window.request.after.magic(), (0, 0));
    assert_eq!(window.after.pending_skills(), [0; 7]);
    let forced = live
        .prepare_checkpoint(6, &f, occurrence(), true)
        .unwrap()
        .unwrap();
    assert_eq!(forced.request.after, window.request.after);
    // Druid sword level 11 needs 50 tries (SKILLS-0 §2): reaching it writes before 60 s,
    // with any leftover kept and every family banked in the one receipt.
    live.record_skill_tries(SkillFamily::Sword, 45, 7).unwrap();
    live.record_skill_tries(SkillFamily::Fishing, 3, 7).unwrap();
    let advance = live
        .prepare_checkpoint(8, &f, occurrence(), false)
        .unwrap()
        .unwrap();
    assert_eq!(advance.request.after.skills()[2], (11, 5));
    assert_eq!(advance.request.after.skills()[6], (10, 3));
    assert_eq!(advance.request.cause, BuildCause::Training);
    // A hit takes its time before it waits; a newer change in between does not cost its tries.
    live.record_skill_tries(SkillFamily::Fist, 1, 6).unwrap();
    assert_eq!(live.pending_skills()[0], 1);
    assert_eq!(live.last_cast_micros, Some(7));
}
#[test]
fn a_cast_banks_mana_only_and_keeps_skill_tries_pending() {
    let f = formula();
    let mut live = LiveManaTraining::from_owned_build(&seed());
    live.record_skill_tries(SkillFamily::Sword, 60, 1).unwrap();
    let TrainingStage::Durable(cast) = live.prepare_paid_cast(1600, 2, &f, occurrence()).unwrap()
    else {
        panic!()
    };
    assert_eq!(cast.request.after.magic(), (1, 0));
    assert_eq!(cast.request.after.skills(), seed().skills());
    assert_eq!(cast.after.pending_skills()[2], 60);
    // The cast keeps the skill window opened by the first try at t=1.
    assert!(
        cast.after
            .prepare_checkpoint(60_000_001, &f, occurrence(), false)
            .unwrap()
            .is_some()
    );
    let mut slow = LiveManaTraining::from_owned_build(&seed());
    slow.record_skill_tries(SkillFamily::Sword, 5, 1).unwrap();
    let TrainingStage::Durable(slow_cast) =
        slow.prepare_paid_cast(1600, 2, &f, occurrence()).unwrap()
    else {
        panic!()
    };
    assert!(
        slow_cast
            .after
            .prepare_checkpoint(60_000_000, &f, occurrence(), false)
            .unwrap()
            .is_none()
    );
    let window = slow_cast
        .after
        .prepare_checkpoint(60_000_001, &f, occurrence(), false)
        .unwrap()
        .unwrap();
    assert_eq!(window.request.after.skills()[2], (10, 5));
    let TrainingStage::Live(only_mana) = live.prepare_paid_cast(20, 3, &f, occurrence()).unwrap()
    else {
        panic!()
    };
    assert_eq!(only_mana.pending_skills()[2], 60);
    let bank = cast
        .after
        .prepare_checkpoint(4, &f, occurrence(), false)
        .unwrap()
        .unwrap();
    assert_eq!(bank.request.after.skills()[2], (11, 10));
    assert_eq!(bank.request.after.magic(), (1, 0));
}
#[test]
fn a_skill_level_is_live_only_after_its_checkpoint_receipt() {
    use crate::domain::{CharacterId, CharacterRevision};
    let f = formula();
    let facts = crate::spell::cast::CharacterCastFacts {
        vocation: crate::spell::Vocation::Druid,
        level: 8,
        magic_level: 0,
        max_health: 185,
        max_mana: 90,
        max_soul: 100,
    };
    let mut state = crate::spell::cast::PlayerSpellState::new(facts, 0, 0).unwrap();
    // Without owned training (the production off switch) nothing trains.
    assert_eq!(
        state
            .train_skill(SkillFamily::Sword, 1, &f, |c| c.melee_hit(
                oteryn_gameplay_progression::hit_training::HitBlock::Unblocked
            ))
            .unwrap(),
        TrainedSkill::default()
    );
    state.load_owned_build(&seed()).unwrap();
    state.enable_owned_training(&seed(), &f).unwrap();
    assert!(!state.has_training_to_flush());
    // 49 of the 50 druid sword tries wait for the cadence; the 50th is due at once.
    assert_eq!(
        state
            .train_skill(SkillFamily::Sword, 2, &f, |_| 49)
            .unwrap(),
        TrainedSkill {
            tries: 49,
            checkpoint_due: false
        }
    );
    assert!(
        state
            .prepare_training_checkpoint(2, &f, occurrence(), false)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        state.train_skill(SkillFamily::Sword, 2, &f, |_| 1).unwrap(),
        TrainedSkill {
            tries: 1,
            checkpoint_due: true
        }
    );
    assert!(state.has_training_to_flush());
    assert_eq!(state.owned_skills.unwrap()[2], 10);
    let prepared = state
        .prepare_training_checkpoint(3, &f, occurrence(), false)
        .unwrap()
        .unwrap();
    let receipt = CommittedBuildChange {
        occurrence: occurrence(),
        character_id: CharacterId::from_bytes([
            7, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 7,
        ])
        .unwrap(),
        original_character_revision: CharacterRevision::new(1).unwrap(),
        committed_character_revision: CharacterRevision::new(2).unwrap(),
        cause: BuildCause::Training,
        before: prepared.request.before.clone(),
        after: prepared.request.after.clone(),
        pruned_stance: None,
    };
    state
        .commit_training_checkpoint(prepared, &receipt)
        .unwrap();
    assert_eq!(state.owned_skills.unwrap()[2], 11);
    assert!(!state.has_training_to_flush());
}
fn test_fence() -> crate::durability::character_progression::CurrentCharacterGameplayFence {
    use crate::domain::{CharacterId, CharacterRevision};
    use crate::foundation::{
        ChannelId, ConnectionGeneration, GameSessionId, RuntimeScopeRefV1,
        ScopeOwnershipGeneration, WorldId,
    };
    let id = |seed: u8| {
        [
            seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
        ]
    };
    crate::durability::character_progression::CurrentCharacterGameplayFence {
        character_id: CharacterId::from_bytes(id(7)).unwrap(),
        game_session_id: GameSessionId::decode(&id(3)).unwrap(),
        connection_generation: ConnectionGeneration::new(1).unwrap(),
        character_lease_generation: 1,
        runtime_scope: RuntimeScopeRefV1::channel(
            WorldId::decode(&id(4)).unwrap(),
            ChannelId::decode(&id(5)).unwrap(),
        ),
        scope_ownership_generation: ScopeOwnershipGeneration::new(1).unwrap(),
        expected_character_revision: CharacterRevision::new(1).unwrap(),
    }
}
#[test]
fn hits_during_a_retained_checkpoint_merge_and_their_level_commits() {
    use crate::domain::{CharacterId, CharacterRevision};
    let f = formula();
    let facts = crate::spell::cast::CharacterCastFacts {
        vocation: crate::spell::Vocation::Druid,
        level: 8,
        magic_level: 0,
        max_health: 185,
        max_mana: 90,
        max_soul: 100,
    };
    let mut state = crate::spell::cast::PlayerSpellState::new(facts, 0, 0).unwrap();
    state.load_owned_build(&seed()).unwrap();
    state.enable_owned_training(&seed(), &f).unwrap();
    let receipt_for = |prepared: &PreparedManaTraining, revision: u64| CommittedBuildChange {
        occurrence: prepared.request.occurrence,
        character_id: CharacterId::from_bytes([
            7, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 7,
        ])
        .unwrap(),
        original_character_revision: CharacterRevision::new(revision).unwrap(),
        committed_character_revision: CharacterRevision::new(revision + 1).unwrap(),
        cause: BuildCause::Training,
        before: prepared.request.before.clone(),
        after: prepared.request.after.clone(),
        pruned_stance: None,
    };
    // A forced checkpoint is retained: its save returned `Unknown`.
    state
        .train_skill(SkillFamily::Sword, 1, &f, |_| 10)
        .unwrap();
    let prepared = state
        .prepare_training_checkpoint(2, &f, occurrence(), true)
        .unwrap()
        .unwrap();
    state
        .retain_training_checkpoint(RetainedTrainingCheckpoint::new(
            test_fence(),
            prepared.clone(),
            f.digest(),
        ))
        .unwrap();
    // Hits after it are kept, and the one that reaches a level is still due at once.
    assert_eq!(
        state
            .train_skill(SkillFamily::Sword, 3, &f, |_| 39)
            .unwrap(),
        TrainedSkill {
            tries: 39,
            checkpoint_due: false
        }
    );
    assert_eq!(
        state.train_skill(SkillFamily::Sword, 4, &f, |_| 1).unwrap(),
        TrainedSkill {
            tries: 1,
            checkpoint_due: true
        }
    );
    // The retry commits the retained receipt and merges the later tries.
    let retained = state.pending_training_checkpoint().unwrap().clone();
    let receipt = receipt_for(&retained.prepared, 1);
    state
        .commit_training_checkpoint(retained.prepared, &receipt)
        .unwrap();
    assert_eq!(state.owned_skills.unwrap()[2], 10);
    assert!(state.has_training_to_flush());
    // The save drains it before reporting `Saved`: the reached level writes at once, without waiting for the cadence.
    let level = state
        .prepare_training_checkpoint(5, &f, occurrence(), false)
        .unwrap()
        .unwrap();
    assert!(state.training_successor_due(&f, false));
    assert_eq!(level.request.after.skills()[2], (11, 0));
    let receipt = receipt_for(&level, 2);
    state.commit_training_checkpoint(level, &receipt).unwrap();
    assert_eq!(state.owned_skills.unwrap()[2], 11);
    assert!(!state.has_training_to_flush());
    assert!(!state.training_successor_due(&f, false));
}
#[test]
fn a_forced_save_drains_post_checkpoint_tries_below_a_level() {
    use crate::domain::{CharacterId, CharacterRevision};
    let f = formula();
    let facts = crate::spell::cast::CharacterCastFacts {
        vocation: crate::spell::Vocation::Druid,
        level: 8,
        magic_level: 0,
        max_health: 185,
        max_mana: 90,
        max_soul: 100,
    };
    let mut state = crate::spell::cast::PlayerSpellState::new(facts, 0, 0).unwrap();
    state.load_owned_build(&seed()).unwrap();
    state.enable_owned_training(&seed(), &f).unwrap();
    let receipt_for = |prepared: &PreparedManaTraining| CommittedBuildChange {
        occurrence: prepared.request.occurrence,
        character_id: CharacterId::from_bytes([
            7, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 7,
        ])
        .unwrap(),
        original_character_revision: CharacterRevision::new(1).unwrap(),
        committed_character_revision: CharacterRevision::new(2).unwrap(),
        cause: BuildCause::Training,
        before: prepared.request.before.clone(),
        after: prepared.request.after.clone(),
        pruned_stance: None,
    };
    state
        .train_skill(SkillFamily::Sword, 1, &f, |_| 10)
        .unwrap();
    let prepared = state
        .prepare_training_checkpoint(2, &f, occurrence(), true)
        .unwrap()
        .unwrap();
    state
        .retain_training_checkpoint(RetainedTrainingCheckpoint::new(
            test_fence(),
            prepared,
            f.digest(),
        ))
        .unwrap();
    // Tries after the retained checkpoint that reach no level.
    assert!(
        !state
            .train_skill(SkillFamily::Sword, 3, &f, |_| 5)
            .unwrap()
            .checkpoint_due
    );
    let retained = state.pending_training_checkpoint().unwrap().clone();
    let receipt = receipt_for(&retained.prepared);
    state
        .commit_training_checkpoint(retained.prepared, &receipt)
        .unwrap();
    // A cadence save may leave them; a forced (logout) save writes them before `Saved`.
    assert!(!state.training_successor_due(&f, false));
    assert!(state.training_successor_due(&f, true));
    let rest = state
        .prepare_training_checkpoint(4, &f, occurrence(), true)
        .unwrap()
        .unwrap();
    assert_eq!(rest.request.after.skills()[2], (10, 15));
    let receipt = receipt_for(&rest);
    state.commit_training_checkpoint(rest, &receipt).unwrap();
    assert!(!state.training_successor_due(&f, true));
}
#[test]
fn hit_streaks_feed_the_pending_tries() {
    let mut live = LiveManaTraining::from_owned_build(&seed());
    let tries = live
        .hits_mut()
        .melee_hit(oteryn_gameplay_progression::hit_training::HitBlock::Unblocked);
    live.record_skill_tries(SkillFamily::Club, tries, 1)
        .unwrap();
    let tries = live.hits_mut().block_hit(true);
    live.record_skill_tries(SkillFamily::Shielding, tries, 2)
        .unwrap();
    live.record_skill_tries(SkillFamily::Fist, 0, 3).unwrap();
    assert_eq!(live.pending_skills(), [0, 1, 0, 0, 0, 1, 0]);
}

#[test]
fn checkpoint_preflight_distinguishes_empty_early_due_and_retained_training()
-> Result<(), TrainingError> {
    use crate::spell::cast::{CharacterCastFacts, PlayerSpellState};

    let f = formula();
    let Some(mut state) = PlayerSpellState::new(
        CharacterCastFacts {
            vocation: crate::spell::Vocation::Druid,
            level: 8,
            magic_level: 0,
            max_health: 185,
            max_mana: 90,
            max_soul: 100,
        },
        0,
        0,
    ) else {
        return Err(TrainingError::StaleReceipt);
    };
    state
        .load_owned_build(&seed())
        .map_err(|_| TrainingError::StaleReceipt)?;
    state.enable_owned_training(&seed(), &f)?;
    assert!(!state.training_checkpoint_due_at(&f, 1, true));
    state.train_skill(SkillFamily::Sword, 1, &f, |_| 1)?;
    assert!(!state.training_checkpoint_due_at(&f, CHECKPOINT_CADENCE_MICROS, false));
    assert!(state.training_checkpoint_due_at(&f, CHECKPOINT_CADENCE_MICROS + 1, false));
    let prepared = state
        .prepare_training_checkpoint(2, &f, occurrence(), true)?
        .ok_or(TrainingError::StaleReceipt)?;
    state.retain_training_checkpoint(RetainedTrainingCheckpoint::new(
        test_fence(),
        prepared,
        f.digest(),
    ))?;
    assert!(state.training_checkpoint_due_at(&f, 2, false));
    Ok(())
}

#[test]
fn a_cast_in_the_list_banks_its_mana_and_never_writes_a_build() -> Result<(), TrainingError> {
    use crate::domain::{CharacterId, CharacterRevision};
    use crate::spell::cast::{CharacterCastFacts, PlayerSpellState};

    let f = formula();
    let build = DurableBuildState::new("druid", (0, 1_590), [(10, 0); 7])
        .map_err(|_| TrainingError::InvalidBuild)?;
    let mut before = PlayerSpellState::new(
        CharacterCastFacts {
            vocation: crate::spell::Vocation::Druid,
            level: 10,
            magic_level: 0,
            max_health: 185,
            max_mana: 90,
            max_soul: 100,
        },
        0,
        0,
    )
    .ok_or(TrainingError::InvalidBuild)?;
    before
        .load_owned_build(&build)
        .map_err(|_| TrainingError::InvalidBuild)?;
    before.enable_owned_training(&build, &f)?;
    let cast = |before: &PlayerSpellState, now| -> Result<_, TrainingError> {
        let mut paid = before.clone();
        paid.mana -= 20;
        paid.revision += 1;
        let anchor = paid
            .payment_anchor_from(before)
            .ok_or(TrainingError::InvalidBuild)?;
        let training = before.prepare_paid_training(&paid, &anchor, &f, occurrence(), now)?;
        let after = training.qualified_preview(&paid)?;
        Ok((training, after))
    };
    // The cast reaches magic level 1. Without the list it writes the build itself.
    let (direct, _) = cast(&before, 5)?;
    assert!(direct.request().is_some());
    // With the list it writes nothing, also when the window of a checkpoint is over.
    before.train_through_the_list();
    let (_, first) = cast(&before, 5)?;
    let (listed, after) = cast(&first, 5 + CHECKPOINT_CADENCE_MICROS)?;
    assert!(listed.request().is_none());
    assert_eq!(after.character_facts().magic_level, 0);
    assert!(after.training_checkpoint_due_at(&f, 6, false));
    // A cast that took its time before the last change still pays and still earns.
    assert!(cast(&first, 4).is_ok());

    // The next record of the list takes the level, and the actor plays with it before the save.
    let prepared = after
        .prepare_training_checkpoint(6 + CHECKPOINT_CADENCE_MICROS, &f, occurrence(), true)?
        .ok_or(TrainingError::StaleReceipt)?;
    let request = prepared.request.clone();
    assert_eq!(request.before, build);
    assert_eq!(request.after.magic(), (1, 30));
    let revision = CharacterRevision::new(1).map_err(|_| TrainingError::StaleReceipt)?;
    let receipt = CommittedBuildChange {
        occurrence: request.occurrence,
        character_id: CharacterId::from_bytes(*request.occurrence.as_bytes())
            .map_err(|_| TrainingError::StaleReceipt)?,
        original_character_revision: revision,
        committed_character_revision: revision,
        cause: request.cause,
        before: request.before,
        after: request.after.clone(),
        pruned_stance: None,
    };
    let mut trained = after;
    trained.commit_training_checkpoint(prepared, &receipt)?;
    assert_eq!(trained.played_build(&build), &request.after);
    assert!(
        trained
            .owned_effective_skills(trained.played_build(&build), 7)
            .is_ok()
    );
    assert!(trained.owned_effective_skills(&build, 7).is_err());
    // The stored build of another vocation is never overlaid.
    let sorcerer = DurableBuildState::new("sorcerer", (0, 0), [(10, 0); 7])
        .map_err(|_| TrainingError::InvalidBuild)?;
    assert_eq!(trained.played_build(&sorcerer), &sorcerer);
    Ok(())
}
