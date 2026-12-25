// CHARM-2: the Bestiary kill as one more independent descendant of a
// committed creature death, next to loot and XP
// (`combat::settle_creature_death_rewards_with_bestiary`).

use crate::bestiary_postgres_harness::{
    CHANNEL, CHARACTER, Harness, TestResult, WORLD, configured_admin, context, debug, fence, id,
    runtime,
};
use crate::combat::{
    CapturedRewardPrincipal, CombatBestiaryOutcome, CombatDeathRewardBestiaryError,
    CombatDeathRewardXpError, CreatureDeathBestiaryInput, CreatureDeathRewardInput,
    DeathGroundContext, DurabilitySession, ProjectedCreatureDeathFacts, RewardPrincipal,
    RewardProgressionBinding, capture_projected_death_facts,
    settle_creature_death_rewards_with_bestiary,
};
use crate::combat::{
    LootDefinitionRef, LootSelectionAlgorithm, LootTableDefinition, LootTableEntry,
};
use crate::domain::bestiary::{BestiaryError, BestiaryRace};
use crate::domain::progression::{FiniteProgressionPolicy, LevelThreshold};
use crate::durability::bestiary_progress::BestiaryKillOutcome;
use crate::durability::character_progression::{
    CharacterProgressionError, ExperienceCommitOutcome,
};
use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ChannelId, CombatDeathFixture, ExactActorRef, ScopeOwnershipGeneration, WorldId,
};
use oteryn_simulation_determinism::{ExactI64, RoundingMode};

/// SPELL-LOCK-2 §1.2: the settle holds the death Channel's lane; a fresh lane stands in for the
/// Channel runtime this PostgreSQL case does not own. The scoped lane API preserves
/// that exact Channel death scope; it does not substitute another scope or generation.
async fn settle_on_fresh_lane<const N: usize>(
    facts: crate::combat::ProjectedCreatureDeathFacts,
    session: &crate::combat::DurabilitySession<'_, '_, '_>,
    slot: &mut crate::durability::character_revision_sequencer::RevisionSlot,
    input: crate::combat::CreatureDeathRewardInput<N>,
    bestiary: crate::combat::CreatureDeathBestiaryInput,
) -> TestResult<crate::combat::CreatureDeathRewardWithBestiaryOutcome> {
    let permit = SpellLanePermit::of_fresh_scope(facts.death.runtime_scope()).await?;
    settle_creature_death_rewards_with_bestiary(&permit, facts, session, slot, input, bestiary)
        .await
        .map_err(|error| debug(error).into())
}

const RAT: &str = "oteryn:creature.rat";
const RAT_XP: i64 = 5;
const DEATH_AT_MS: u64 = 10_000_000;

fn death_fixture() -> TestResult<CombatDeathFixture> {
    CombatDeathFixture::new(
        WorldId::decode(&id(WORLD)).map_err(debug)?,
        ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
        ScopeOwnershipGeneration::new(1).map_err(debug)?,
    )
    .map_err(|error| debug(error).into())
}

fn definition(family: &str, key: &str) -> LootDefinitionRef {
    LootDefinitionRef::new(family, key, "VSL_COMBAT_FIXTURE_PROFILE/v1")
}

fn input(xp_amount: i64) -> TestResult<CreatureDeathRewardInput<2>> {
    input_at(xp_amount, 1)
}

/// The reward input of a later kill: the principal's fence expects `revision`.
fn input_at(xp_amount: i64, revision: u64) -> TestResult<CreatureDeathRewardInput<2>> {
    let context = context();
    Ok(CreatureDeathRewardInput {
        recorded: None,
        boss_achievement: None,
        tutorial_corruptor: None,
        atomic_source_loot: false,
        corpse_item: Some(definition("ItemType", "fixture:bestiary.item.rat_corpse")),
        loot_table_ref: Some(definition("LootTable", "fixture:bestiary.loot.rat")),
        loot_table: LootTableDefinition {
            algorithm: LootSelectionAlgorithm::IndependentBernoulliPpm,
            entries: vec![LootTableEntry {
                item: definition("ItemType", "fixture:bestiary.item.cheese"),
                min_count: 1,
                max_count: 1,
                probability_ppm: Some(1_000_000),
                details: Default::default(),
            }],
        },
        ground: DeathGroundContext {
            boss_spawn: None,
            map_revision: "fixture:bestiary.map.r1".into(),
            content_revision: "fixture:bestiary.content.r1".into(),
            ruleset_revision: "fixture:bestiary.ruleset.r1".into(),
            sim_revision: "fixture:bestiary.sim.r1".into(),
            native_room_placement_context: b"fixture:bestiary.room".to_vec(),
        },
        inflight_loot_mints_before_this_death: 0,
        reward_principals: vec![RewardPrincipal {
            gameplay_fence: fence(revision)?,
        }],
        xp_amount: ExactI64::new(xp_amount),
        progression: Some(RewardProgressionBinding {
            context: context.clone(),
            policy_revision: "policy-1".into(),
            reward_revision: "reward-1".into(),
            policy: FiniteProgressionPolicy {
                context,
                policy_revision: "policy-1".into(),
                reward_revision: "reward-1".into(),
                death_policy_revision: "death-1".into(),
                declared_difference_revision: "declaration-1".into(),
                thresholds: [
                    LevelThreshold {
                        level: 1,
                        minimum_experience: ExactI64::new(0),
                    },
                    LevelThreshold {
                        level: 2,
                        minimum_experience: ExactI64::new(1000),
                    },
                ],
                terminal_exclusive_experience: ExactI64::new(2000),
                death_loss_numerator: 1,
                death_loss_denominator: 10,
                death_loss_rounding: RoundingMode::Floor,
            },
        }),
    })
}

fn bestiary(race: bool) -> TestResult<CreatureDeathBestiaryInput> {
    Ok(CreatureDeathBestiaryInput {
        boss: None,
        corpse_source: None,
        talisman: None,
        listed: false,
        race: if race {
            Some(BestiaryRace::new(RAT, "definition-r1", vec![5, 50, 500]).map_err(debug)?)
        } else {
            None
        },
    })
}

fn capture(
    fixture: &mut CombatDeathFixture,
    actor: ExactActorRef,
    last_damage_before_death_ms: i64,
) -> TestResult<ProjectedCreatureDeathFacts> {
    let death_at_ms = DEATH_AT_MS;
    let principal_last_damage_at_ms =
        u64::try_from(i64::try_from(death_at_ms)? - last_damage_before_death_ms)?;
    let fence = fence(1)?;
    let principal = CapturedRewardPrincipal {
        character: crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
            .map_err(debug)?,
        lease_generation: fence.character_lease_generation,
        session: fence.game_session_id,
        actor,
    };
    capture_projected_death_facts(
        &mut fixture.borrow_combat_death(),
        actor,
        principal,
        Some(principal_last_damage_at_ms),
        death_at_ms,
    )
    .map_err(|error| debug(error).into())
}

async fn progress_rows(harness: &Harness) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT race_key, kill_count FROM game_character_bestiary_progress \
          WHERE character_id = encode($1,'hex')::uuid ORDER BY race_key",
    )
    .bind(id(CHARACTER).as_slice())
    .fetch_all(&harness.pool)
    .await?)
}

#[test]
fn a_credited_death_counts_its_race_once_after_loot_and_xp_and_replays() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        // A bootstrap-only Character: the XP descendant initializes it first.
        let harness = Harness::create(admin, "credited", false).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let session = DurabilitySession {
            root: &harness.root,
            authority: &authority,
            node: &harness.node,
        };
        let mut fixture = death_fixture()?;
        fixture
            .strike("fixture:bestiary.strike.lethal", CombatDeathFixture::HEALTH)
            .map_err(debug)?;
        let actor = fixture.actor();

        let mut settled = Vec::new();
        for attempt in 0..2 {
            fixture.project_death().map_err(debug)?;
            // A replay resends the exact same request (fence revision 1).
            let mut slot = CharacterRevisionSequencer::new()
                .acquire(fence(1)?.character_id)
                .await;
            let outcome = settle_on_fresh_lane(
                capture(&mut fixture, actor, 300_000)?,
                &session,
                &mut slot,
                input(RAT_XP)?,
                bestiary(true)?,
            )
            .await
            .map_err(debug)?;
            outcome
                .rewards
                .loot
                .map_err(debug)?
                .ok_or("fixture physical corpse")?;
            let xp = outcome.rewards.xp.map_err(debug)?;
            let kill = match outcome.bestiary.map_err(debug)? {
                CombatBestiaryOutcome::Recorded(kill) => kill,
                other => return Err(format!("kill was not recorded: {other:?}").into()),
            };
            match (attempt, &xp, &kill) {
                (0, ExperienceCommitOutcome::Committed(_), BestiaryKillOutcome::Committed(_))
                | (
                    1,
                    ExperienceCommitOutcome::AlreadyCommitted(_),
                    BestiaryKillOutcome::AlreadyCommitted(_),
                ) => {}
                outcomes => return Err(format!("unexpected outcomes: {outcomes:?}").into()),
            }
            settled.push((xp, kill));
        }
        let (BestiaryKillOutcome::Committed(first) | BestiaryKillOutcome::AlreadyCommitted(first)) =
            &settled[0].1
        else {
            return Err("missing kill".into());
        };
        let (ExperienceCommitOutcome::Committed(award)
        | ExperienceCommitOutcome::AlreadyCommitted(award)) = &settled[0].0;
        // XP advanced 1 -> 2; the kill, written after it, advanced 2 -> 3
        // under the same (death, character) occurrence.
        assert_eq!(award.committed_character_revision.get(), 2);
        assert_eq!(first.original_character_revision.get(), 2);
        assert_eq!(first.committed_character_revision.get(), 3);
        assert_eq!(first.occurrence.as_bytes(), award.occurrence.as_bytes());
        assert_eq!((first.kill_count_before, first.kill_count_after), (0, 1));
        assert_eq!(harness.root_revision().await?, "3");
        assert_eq!(harness.count("game_character_xp_receipts").await?, 1);
        assert_eq!(
            harness
                .count("game_character_bestiary_kill_receipts")
                .await?,
            1
        );
        assert_eq!(progress_rows(&harness).await?, vec![(RAT.to_owned(), 1)]);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn a_non_bestiary_or_uncredited_death_counts_nothing_and_never_touches_loot_or_xp() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        for (tag, race, last_damage_before_death_ms) in [
            ("no_race", false, 0),
            ("late", true, 300_001),
            ("future", true, -1),
        ] {
            let harness = Harness::create(admin.clone(), tag, false).await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let session = DurabilitySession {
                root: &harness.root,
                authority: &authority,
                node: &harness.node,
            };
            let mut fixture = death_fixture()?;
            fixture
                .strike("fixture:bestiary.strike.lethal", CombatDeathFixture::HEALTH)
                .map_err(debug)?;
            fixture.project_death().map_err(debug)?;
            let actor = fixture.actor();
            let mut slot = CharacterRevisionSequencer::new()
                .acquire(fence(1)?.character_id)
                .await;
            let outcome = settle_on_fresh_lane(
                capture(&mut fixture, actor, last_damage_before_death_ms)?,
                &session,
                &mut slot,
                input(RAT_XP)?,
                bestiary(race)?,
            )
            .await
            .map_err(debug)?;
            assert_eq!(
                outcome
                    .rewards
                    .loot
                    .map_err(debug)?
                    .ok_or("fixture physical corpse")?
                    .entries
                    .len(),
                1
            );
            assert!(matches!(
                outcome.rewards.xp,
                Ok(ExperienceCommitOutcome::Committed(_))
            ));
            match (tag, outcome.bestiary) {
                ("no_race", Ok(CombatBestiaryOutcome::NotABestiaryRace))
                | ("late", Ok(CombatBestiaryOutcome::OutsideCreditWindow))
                | (
                    "future",
                    Err(CombatDeathRewardBestiaryError::Credit(
                        BestiaryError::InvalidCreditEvidence,
                    )),
                ) => {}
                (tag, other) => return Err(format!("{tag}: unexpected {other:?}").into()),
            }
            assert_eq!(harness.root_revision().await?, "2");
            assert_eq!(
                harness
                    .count("game_character_bestiary_kill_receipts")
                    .await?,
                0
            );
            assert!(progress_rows(&harness).await?.is_empty());
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
        }
        Ok(())
    })
}

#[test]
fn a_failed_xp_award_neither_blocks_the_kill_nor_is_rolled_back_by_it() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "xp_fail", false).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let session = DurabilitySession {
            root: &harness.root,
            authority: &authority,
            node: &harness.node,
        };
        let mut fixture = death_fixture()?;
        fixture
            .strike("fixture:bestiary.strike.lethal", CombatDeathFixture::HEALTH)
            .map_err(debug)?;
        fixture.project_death().map_err(debug)?;
        let actor = fixture.actor();
        // Past the policy's terminal experience: the award is refused by the
        // calculator after initialization; the revision stays at one.
        let mut slot = CharacterRevisionSequencer::new()
            .acquire(fence(1)?.character_id)
            .await;
        let outcome = settle_on_fresh_lane(
            capture(&mut fixture, actor, 0)?,
            &session,
            &mut slot,
            input(5_000)?,
            bestiary(true)?,
        )
        .await
        .map_err(debug)?;
        assert!(matches!(
            outcome.rewards.xp,
            Err(CombatDeathRewardXpError::Progression(
                CharacterProgressionError::Calculation(_)
            ))
        ));
        outcome
            .rewards
            .loot
            .map_err(debug)?
            .ok_or("fixture physical corpse")?;
        let Ok(CombatBestiaryOutcome::Recorded(BestiaryKillOutcome::Committed(kill))) =
            outcome.bestiary
        else {
            return Err("the kill must commit despite the XP failure".into());
        };
        assert_eq!(kill.original_character_revision.get(), 1);
        assert_eq!(kill.committed_character_revision.get(), 2);
        assert_eq!(harness.count("game_character_xp_receipts").await?, 0);
        assert_eq!(harness.root_revision().await?, "2");
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

const TERRIFIED_ELEPHANT: &str = "oteryn:creature.terrified_elephant";
const HUNTING_PERMIT: &str = "oteryn:achievement/hunting_permit";
const TRAIL_OF_THE_APE_GOD: &str = "oteryn:achievement/trail_of_the_ape_god";

/// One credited kill of `race` by a creature of the Channel scope `generation`, so every
/// generation is a distinct death; the principal's fence expects `revision`.
async fn settle_kill(
    session: &DurabilitySession<'_, '_, '_>,
    generation: u64,
    revision: u64,
    race: BestiaryRace,
) -> TestResult<BestiaryKillOutcome> {
    let mut fixture = CombatDeathFixture::new(
        WorldId::decode(&id(WORLD)).map_err(debug)?,
        ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
        ScopeOwnershipGeneration::new(generation).map_err(debug)?,
    )
    .map_err(debug)?;
    fixture
        .strike("fixture:bestiary.strike.lethal", CombatDeathFixture::HEALTH)
        .map_err(debug)?;
    fixture.project_death().map_err(debug)?;
    let actor = fixture.actor();
    let mut slot = CharacterRevisionSequencer::new()
        .acquire(fence(revision)?.character_id)
        .await;
    let outcome = settle_on_fresh_lane(
        capture(&mut fixture, actor, 0)?,
        session,
        &mut slot,
        input_at(RAT_XP, revision)?,
        CreatureDeathBestiaryInput {
            boss: None,
            corpse_source: None,
            talisman: None,
            listed: false,
            race: Some(race),
        },
    )
    .await
    .map_err(debug)?;
    match outcome.bestiary.map_err(debug)? {
        CombatBestiaryOutcome::Recorded(kill) => Ok(kill),
        other => Err(format!("kill was not recorded: {other:?}").into()),
    }
}

async fn achievements(harness: &Harness) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements ORDER BY achievement_key",
    )
    .fetch_all(&harness.pool)
    .await?)
}

#[test]
fn completing_a_bestiary_entry_grants_hunting_permit_once_per_account() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "hunting_permit", false).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let session = DurabilitySession {
            root: &harness.root,
            authority: &authority,
            node: &harness.node,
        };
        // A one-kill entry completes on its first kill; the replay of that kill is the same
        // occurrence and grants nothing more.
        let race = || BestiaryRace::new(RAT, "definition-r1", vec![1]).map_err(debug);
        for _replay in 0..2 {
            settle_kill(&session, 1, 1, race()?).await?;
            assert_eq!(achievements(&harness).await?, [HUNTING_PERMIT]);
            assert_eq!(
                harness
                    .count("game_account_achievement_grant_requests")
                    .await?,
                1
            );
        }
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[test]
fn the_fifth_terrified_elephant_kill_grants_trail_of_the_ape_god() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    runtime()?.block_on(async move {
        let harness = Harness::create(admin, "ape_god", false).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let session = DurabilitySession {
            root: &harness.root,
            authority: &authority,
            node: &harness.node,
        };
        // Each kill advances the revision twice: its XP award, then its Bestiary kill.
        let race = || BestiaryRace::new(TERRIFIED_ELEPHANT, "definition-r1", vec![25, 250, 500]);
        for kill in 1..=6_u64 {
            let outcome =
                settle_kill(&session, kill, 1 + 2 * (kill - 1), race().map_err(debug)?).await?;
            assert!(matches!(outcome, BestiaryKillOutcome::Committed(_)));
            let expected: &[&str] = if kill < 5 {
                &[]
            } else {
                &[TRAIL_OF_THE_APE_GOD]
            };
            assert_eq!(achievements(&harness).await?, expected, "kill {kill}");
        }
        // The sixth kill finds the fact held and records no second request.
        assert_eq!(
            harness
                .count("game_account_achievement_grant_requests")
                .await?,
            1
        );
        assert_eq!(
            progress_rows(&harness).await?,
            vec![(TERRIFIED_ELEPHANT.to_owned(), 6)]
        );
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}
