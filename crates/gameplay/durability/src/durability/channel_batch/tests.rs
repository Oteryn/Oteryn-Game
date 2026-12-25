#![allow(clippy::expect_used)]
//! The rules of a save that need no database. The statements are proven by
//! `apps/game-server/tests/support/authority_cases/channel_batch.rs`.
use super::super::bestiary_progress::BestiaryKillOccurrence;
use super::super::character_build::skill_tries_required;
use super::super::task_board::BountyTalismanSnapshot;
use super::*;
use crate::domain::bestiary::BestiaryRace;
use crate::domain::progression::LevelThreshold;
use crate::foundation::{ChannelId, WorldId};
use oteryn_simulation_determinism::RoundingMode;
use std::sync::Arc;

const fn id(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn reward(seed: u8) -> ExperienceRewardOccurrence {
    ExperienceRewardOccurrence::from_bytes(id(seed)).expect("reward")
}

fn session(seed: u8) -> SaveSession {
    SaveSession {
        character: CharacterId::from_bytes(id(seed)).expect("character"),
        game_session: GameSessionId::decode(&id(seed + 100)).expect("session"),
        lease_generation: 1,
    }
}

fn scope() -> RuntimeScopeRefV1 {
    RuntimeScopeRefV1::channel(
        WorldId::decode(&id(42)).expect("world"),
        ChannelId::decode(&id(43)).expect("channel"),
    )
}

/// Level 2 begins at 100, level 3 at 300.
fn rules() -> FiniteProgressionPolicy<String, 3> {
    let revision = |name: &str| format!("{name}-1");
    let context = ProgressionRevisionContext {
        profile: revision("profile"),
        ruleset: revision("ruleset"),
        content: revision("content"),
        simulation: revision("simulation"),
        evidence: revision("evidence"),
        declaration: revision("declaration"),
    };
    let level = |level, minimum| LevelThreshold {
        level,
        minimum_experience: ExactI64::new(minimum),
    };
    FiniteProgressionPolicy {
        context,
        policy_revision: revision("policy"),
        reward_revision: revision("reward"),
        death_policy_revision: revision("death"),
        declared_difference_revision: revision("declaration"),
        thresholds: [level(1, 0), level(2, 100), level(3, 300)],
        terminal_exclusive_experience: ExactI64::new(1_000),
        death_loss_numerator: 1,
        death_loss_denominator: 1,
        death_loss_rounding: RoundingMode::Floor,
    }
}

fn kill(
    sequence: u8,
    session: SaveSession,
    reward: (ExperienceRewardOccurrence, i64),
) -> KillFacts {
    let mut death_key = Vec::with_capacity(52);
    death_key.extend_from_slice(&id(42));
    death_key.extend_from_slice(&id(43));
    death_key.extend_from_slice(&1_u64.to_be_bytes());
    death_key.extend_from_slice(&7_u32.to_be_bytes());
    death_key.extend_from_slice(&u64::from(sequence).to_be_bytes());
    KillFacts {
        death_key,
        principal: session.character,
        creature: "rat".into(),
        base_xp: reward.1,
        death_at_us: 1_700_000_000_000_000,
        shared: false,
        party: None,
        members: vec![KillMember {
            session,
            raw_share: reward.1,
            shared: false,
            party: None,
            modifiers: HuntingXpModifiers {
                prey_slot: None,
                prey_epoch: None,
                prey_grade: None,
                prey_percent: 100,
                xp_boost_percent: 0,
                stamina_minutes: 2_520,
                level: 1,
            },
            reward: Some(reward),
        }],
        bestiary: None,
    }
}

/// Two kills of Character 1 that lead from level 1 to level 2.
fn batch() -> ChannelBatch {
    let rules = rules();
    let before = ExperiencePoint {
        level: 1,
        total: 60,
    };
    let mut save = CharacterSave::new(session(1));
    save.experience = Some(ExperienceGroup {
        occurrence: reward(10),
        before,
        after: rules.award(before, 50).expect("award"),
        rewards: vec![(reward(11), 30), (reward(12), 20)],
    });
    ChannelBatch {
        scope: scope(),
        generation: ScopeOwnershipGeneration::new(1).expect("generation"),
        number: 1,
        id: ChannelBatchId::from_bytes(id(9)).expect("id"),
        rules: Some(Arc::new(rules)),
        characters: vec![save],
        kills: vec![
            kill(1, session(1), (reward(11), 30)),
            kill(2, session(1), (reward(12), 20)),
        ],
    }
}

#[test]
fn a_group_is_the_sum_of_its_kills_over_a_level_up() {
    let good = batch();
    assert!(good.valid());
    let group = good.characters[0].experience.clone().expect("group");
    assert_eq!(
        group.after,
        ExperiencePoint {
            level: 2,
            total: 110
        }
    );

    let mut wrong_sum = batch();
    wrong_sum.kills.pop();
    assert!(!wrong_sum.valid(), "a reward without its kill");
    let mut wrong_end = batch();
    if let Some(group) = &mut wrong_end.characters[0].experience {
        group.after.total += 1;
    }
    assert!(!wrong_end.valid(), "the end is not the sum");
    let mut no_reward = batch();
    if let Some(group) = &mut no_reward.characters[0].experience {
        group.rewards.pop();
    }
    assert!(!no_reward.valid(), "a kill without its reward");
}

#[test]
fn a_reward_is_in_one_save_only_once() {
    let mut twice = batch();
    twice.kills.push(kill(3, session(1), (reward(12), 20)));
    assert!(!twice.valid(), "one reward for two kills");
    let mut same_id = batch();
    if let Some(group) = &mut same_id.characters[0].experience {
        group.rewards[0].0 = group.occurrence;
    }
    assert!(!same_id.valid(), "the group has the id of a reward");
}

#[test]
fn a_bestiary_kill_needs_the_rules_that_its_receipt_names() {
    let race =
        BestiaryRace::new("oteryn:creature.rat", "definition-1", vec![1, 2, 3]).expect("race");
    let mut credited = batch();
    credited.kills[1].bestiary = Some(BestiaryCredit::of(
        BestiaryKillOccurrence::from_bytes(id(12)).expect("occurrence"),
        &race,
        &BountyTalismanSnapshot::default(),
    ));
    assert!(credited.valid());
    assert!(credited.progressing().contains(&session(1).character));

    // Without experience, so that nothing else asks for the rules.
    credited.characters[0].experience = None;
    for kill in &mut credited.kills {
        kill.members[0].reward = None;
    }
    assert!(credited.valid(), "a kill without experience still counts");
    credited.rules = None;
    assert!(!credited.valid(), "no rules for the receipt");
}

#[test]
fn a_kill_belongs_to_this_owner_and_to_sessions_of_the_save() {
    let mut newer_owner = batch();
    newer_owner.generation = ScopeOwnershipGeneration::new(2).expect("generation");
    assert!(!newer_owner.valid(), "deaths of the owner before");
    let mut stranger = batch();
    stranger.kills[0].members[0].session.lease_generation = 2;
    assert!(!stranger.valid(), "a member under another lease");
    let mut unsorted = batch();
    unsorted
        .characters
        .insert(0, CharacterSave::new(session(2)));
    assert!(!unsorted.valid(), "locks are taken in Character order");
}

struct Table;

impl BuildFormula for Table {
    fn required(&self, _: &str, family: usize, level: u16) -> Option<u64> {
        if family == 0 {
            return Some(100 * u64::from(level));
        }
        skill_tries_required(50, 1.1, level)
    }

    fn digest(&self) -> [u8; 32] {
        [1; 32]
    }

    fn content_revision(&self) -> &str {
        "content-1"
    }
}

fn build(sword: (u16, u64)) -> DurableBuildState {
    let mut skills = [(10, 0); 7];
    skills[2] = sword;
    DurableBuildState::new("knight", (0, 0), skills).expect("build")
}

fn training(
    seed: u8,
    from: (u16, u64),
    to: (u16, u64),
    stamina: (u16, u16),
) -> Result<TrainingChange> {
    let occurrence = BuildOccurrence::from_bytes(id(seed)).expect("occurrence");
    TrainingChange::new(occurrence, build(from), build(to), stamina, &Table)
}

#[test]
fn training_changes_join_only_end_to_start() {
    let first = training(1, (10, 0), (10, 40), (2_520, 2_519)).expect("first");
    let second = training(2, (10, 40), (11, 5), (2_519, 2_519)).expect("second");
    let joined = first.then(&second).expect("joined");
    assert_eq!(joined.before(), first.before());
    assert_eq!(joined.after(), second.after());
    assert_eq!(joined.occurrence(), second.occurrence());
    assert_eq!(joined.stamina, (2_520, 2_519));
    assert_eq!(second.then(&first), None);
}

#[test]
fn training_never_loses_progress_or_gains_stamina() {
    assert!(training(1, (10, 5), (10, 4), (100, 100)).is_err());
    assert!(training(1, (10, 5), (10, 6), (100, 101)).is_err());
    assert!(
        training(1, (10, 5), (10, 5), (100, 100)).is_err(),
        "no change"
    );
    assert!(
        training(1, (10, 5), (10, 50), (100, 100)).is_err(),
        "50 tries pay for level 11"
    );
}

/// A save repeats every 40001. The one that a repeat can never cure is raised for a stale loyalty
/// revision, so nothing in this crate may call its function, and the runtime role may not either.
#[test]
fn no_save_meets_a_stale_loyalty_revision() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    // Built here, so that this file does not name it.
    let call = format!("SELECT game_account_loyalty_project_{}", "premium_days");
    let mut folders = vec![root.join("src")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).expect("folder") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let source = std::fs::read_to_string(&path).expect("source");
                assert!(!source.contains(&call), "{}", path.display());
            }
        }
    }
    let migration =
        root.join("../../../apps/game-server/migrations/0925_loyalty_premium_day_projection.sql");
    let migration = std::fs::read_to_string(migration).expect("migration");
    assert!(migration.contains("FROM PUBLIC, oteryn_game_runtime;"));
}
