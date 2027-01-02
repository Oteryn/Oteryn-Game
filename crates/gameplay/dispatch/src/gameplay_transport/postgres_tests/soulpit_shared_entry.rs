//! Real shared entry: a Soul Core debit and fresh Instance session commit together.
//! Crystal 201189f data-global/scripts/quests/soulpit/soulpit_fight.lua:37-106.
#[path = "client_e2e/w07.rs"]
mod client_e2e;
use super::soulpit_shared_entry_fixtures::{admit, admit_inner, prepare_source};

use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult};
use crate::durability::activity_handoff::ActivityHandoffOwner;
use crate::durability::character_last_position::LastVitals;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    AuthenticatedTransportRefV1, GameSessionId, GameSessionState,
};
use crate::gameplay_transport::item_fence_of;

#[path = "soulpit_shared_entry/native.rs"]
pub(super) mod native;
#[path = "soulpit_shared_entry/staff.rs"]
mod staff;

#[test]
fn soulpit_shared_entry_debits_core_and_commits_real_instance_session_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("soulpit-shared-entry", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "soulpit_shared_entry", false, false)
                    .await?;
            super::reset();
            let evidence = prepare_source(&h).await?;
            let deps = Dependencies::new()?;
            initialize_source_level(
                &h,
                deps.admitted.game_session_id,
                crate::domain::soulpit::REQUIRED_LEVEL - 1,
            ).await?;
            admit(&h, &deps, &evidence).await?;
            h.cleanup().await
        })
    })
}

#[test]
fn soulpit_shared_entry_preserves_level_one_without_staff_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("soulpit-level-one", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "soulpit_level_one", false, false)
                .await?;
            super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, async |h| {
                super::reset();
                let evidence = prepare_source(h).await?;
                let deps = Dependencies::new()?;
                initialize_source_level(h, deps.admitted.game_session_id, 1).await?;
                let admitted = admit(h, &deps, &evidence).await?;
                let level: i64 = sqlx::query_scalar(
                    "SELECT level FROM game_character_progression_state WHERE character_id = encode($1,'hex')::uuid",
                )
                .bind(admitted.destination.character_id.as_bytes().as_slice())
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(level, 1, "ordinary Core-funded entry must preserve the starting level");
                // Every join asks for the World's type, also the one into the Instance.
                sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')").bind(id(42).as_slice()).execute(&h.pool).await?;
                sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'soulpit-entry-fixture')").bind(id(42).as_slice()).execute(&h.pool).await?;
                let mut tx = h.pool.begin().await?;
                let world = crate::durability::spell_field_policy::read_world_combat_type_in_transaction(
                    &mut tx,
                    &h.root,
                    admitted.destination.runtime_scope,
                    admitted.destination.scope_ownership_generation.get(),
                )
                .await
                .map_err(debug)?;
                assert_eq!(world, Some(oteryn_gameplay_combat_rules::pvp::WorldPvpType::Open));
                Ok(())
            }).await
        })
    })
}

async fn initialize_source_level(h: &Harness, session: GameSessionId, level: u32) -> TestResult {
    use crate::domain::progression::{
        FiniteProgressionPolicy, LevelThreshold, ProgressionRevisionContext,
    };
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceCommitOutcome, ExperienceRewardOccurrence,
        ProgressionInitializationOutcome, ProgressionInitializationRequest,
    };
    use oteryn_simulation_determinism::{ExactI64, RoundingMode};

    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let fence = h
        .root
        .read_current_gameplay_fence(&authority, session)
        .await
        .map_err(debug)?
        .ok_or("Soulpit source gameplay fence")?;
    let policy = FiniteProgressionPolicy {
        context: ProgressionRevisionContext {
            profile: "profile-1".into(),
            ruleset: "ruleset-1".into(),
            content: "content-1".into(),
            simulation: "simulation-1".into(),
            evidence: "evidence-1".into(),
            declaration: "declaration-1".into(),
        },
        policy_revision: "policy-1".into(),
        reward_revision: "reward-1".into(),
        death_policy_revision: "death-1".into(),
        declared_difference_revision: "declaration-1".into(),
        thresholds: [1_u32, 2, 3, 4, 5, 6, 7, 8].map(|level| LevelThreshold {
            level,
            minimum_experience: ExactI64::new(i64::from(level - 1) * 100),
        }),
        terminal_exclusive_experience: ExactI64::new(800),
        death_loss_numerator: 1,
        death_loss_denominator: 10,
        death_loss_rounding: RoundingMode::Floor,
    };
    let initialized = h
        .root
        .initialize_character_progression(
            &authority,
            &h.node,
            fence,
            ProgressionInitializationRequest {
                context: policy.context.clone(),
                policy_revision: policy.policy_revision.clone(),
                reward_revision: policy.reward_revision.clone(),
                policy: policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    assert!(matches!(
        initialized,
        ProgressionInitializationOutcome::Initialized(_)
    ));
    if level == 1 {
        return Ok(());
    }
    // Higher fixture levels are reached through a typed XP successor.
    let award = h
        .root
        .commit_character_experience(
            &authority,
            &h.node,
            fence,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(97)).map_err(debug)?,
                amount: ExactI64::new(i64::from(level - 1) * 100),
                context: policy.context.clone(),
                policy_revision: policy.policy_revision.clone(),
                reward_revision: policy.reward_revision.clone(),
                policy,
            },
        )
        .await
        .map_err(debug)?;
    let ExperienceCommitOutcome::Committed(award) = award else {
        return Err("Soulpit fixture XP award was not committed".into());
    };
    assert_eq!(award.level_after, level);
    Ok(())
}

#[test]
fn soulpit_terminal_return_requires_checkpoint_and_interrupt_never_grants_mastery_postgres()
-> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("soulpit-terminal-return", || {
        run(async |admin| {
            use crate::durability::activity_handoff::{
                ActivityRefusal, ActivityReturnOutcome, ActivityReturnReason, ActivityReturnRequest,
            };
            use crate::durability::soulpit::{SoulpitAction, SoulpitStepRequest};
            let h =
                Harness::create_with_admission_seed(admin, "soulpit_terminal_return", true, false)
                    .await?;
            super::reset();
            let evidence = prepare_source(&h).await?;
            let deps = Dependencies::new()?;
            let admitted = admit(&h, &deps, &evidence).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let owner = ActivityHandoffOwner::new(h.root.clone());
            let source = admitted.destination.item_fence();
            let placement = owner
                .read_return_placement(&authority, &h.node, source)
                .await?
                .ok_or("Soulpit return placement")?;
            let request = ActivityReturnRequest {
                return_id: id(95),
                handoff_id: admitted.handoff_id,
                command_id: None,
                source,
                destination_game_session_id: GameSessionId::decode(&id(94)).map_err(debug)?,
                destination_transport: Some(
                    AuthenticatedTransportRefV1::decode(&[94; 16]).map_err(debug)?,
                ),
                destination_generation: placement.destination_generation,
                reason: ActivityReturnReason::SoulpitTerminal,
                current_vitals: LastVitals::new(140, 40),
                current_rest: None,
            };
            let mut from_client = request.clone();
            from_client.command_id = Some(1);
            assert_eq!(
                owner
                    .return_participant(&authority, &h.node, from_client)
                    .await?,
                ActivityReturnOutcome::Refused(ActivityRefusal::InvalidInput),
                "terminal Soulpit return is a server lifecycle occurrence"
            );
            assert_eq!(
                owner
                    .return_participant(&authority, &h.node, request.clone())
                    .await?,
                ActivityReturnOutcome::Refused(ActivityRefusal::NotDue)
            );
            assert_eq!(
                FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(source.game_session_id)
                    .await?
                    .0
                    .session_state(),
                GameSessionState::Active
            );
            h.root
                .advance_soulpit(
                    &authority,
                    &h.node,
                    SoulpitStepRequest {
                        handoff_id: admitted.handoff_id,
                        occurrence: id(96),
                        runtime_scope: source.runtime_scope,
                        scope_ownership_generation: source.scope_ownership_generation,
                        expected_revision: 0,
                        now_micros: 1,
                        action: SoulpitAction::Interrupt,
                        survivors: vec![],
                    },
                )
                .await
                .map_err(debug)?;
            let returned = owner
                .return_participant(&authority, &h.node, request.clone())
                .await?;
            let ActivityReturnOutcome::Returned(receipt) = returned else {
                return Err(format!("terminal Soulpit return refused: {returned:?}").into());
            };
            assert_eq!(receipt.destination_scope, placement.destination_scope);
            assert!(matches!(
                owner
                    .return_participant(&authority, &h.node, request.clone())
                    .await?,
                ActivityReturnOutcome::Replayed(_)
            ));
            let (masteries,rewards):(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM game_character_animus_masteries),(SELECT count(*) FROM game_soulpit_survival_rewards)").fetch_one(&h.pool).await?;
            assert_eq!((masteries, rewards), (0, 0));
            let current = FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(request.destination_game_session_id)
                .await?
                .0;
            assert_eq!(current.session_state(), GameSessionState::Active);
            assert_eq!(
                item_fence_of(current)
                    .ok_or("returned Channel fence")?
                    .runtime_scope,
                placement.destination_scope
            );
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
