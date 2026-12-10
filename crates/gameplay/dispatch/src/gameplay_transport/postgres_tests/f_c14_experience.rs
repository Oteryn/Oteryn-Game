use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_progression::{
    CharacterProgressionError, ExperienceAwardRequest, ExperienceCommitOutcome,
    ExperienceRewardOccurrence,
};
use oteryn_simulation_determinism::ExactI64;

#[test]
fn experience_awards_cross_consecutive_tibia_thresholds_without_losing_carry() -> TestResult {
    run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "f_c14_experience", false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let (controller, _) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(controller.active().ok_or("active generation")?);
        let mut admitted = deps.admitted;
        Box::pin(owner.admit_progression_session(&mut admitted)).await;
        let session = admitted.game_session_id;
        let binding = owner
            .progression_binding(session)
            .ok_or("progression binding")?;
        let mut fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("session fence")?;

        // Crystal 201189f8 src/creatures/players/player.cpp:4551 and
        // https://tibia.fandom.com/wiki/Experience_Table put levels 2, 3 and 4
        // at 100, 200 and 400 cumulative XP.
        let mut previous = (0, 1);
        for (occurrence, amount, total, level) in [
            (91, 99, 99, 1),
            (92, 1, 100, 2),
            (93, 99, 199, 2),
            (94, 1, 200, 3),
            (95, 207, 407, 4),
        ] {
            let award = ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(occurrence))
                    .map_err(debug)?,
                amount: ExactI64::new(amount),
                context: binding.context.clone(),
                policy_revision: binding.policy_revision.clone(),
                reward_revision: binding.reward_revision.clone(),
                policy: binding.policy.clone(),
            };
            let outcome = h
                .root
                .commit_character_experience(&authority, &h.node, fence, award)
                .await
                .map_err(debug)?;
            let ExperienceCommitOutcome::Committed(receipt) = outcome else {
                return Err(format!("expected fresh XP commit, got {outcome:?}").into());
            };
            assert_eq!(
                (receipt.experience_before.get(), receipt.level_before),
                previous
            );
            assert_eq!(
                (receipt.experience_after.get(), receipt.level_after),
                (total, level)
            );
            assert_eq!(receipt.experience_awarded.get(), amount);
            let persisted = h
                .root
                .read_character_progression(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .ok_or("persisted progression")?;
            assert_eq!(
                (persisted.total_experience.get(), persisted.level),
                (total, level)
            );
            assert_eq!(
                persisted.character_revision,
                receipt.committed_character_revision
            );
            fence.expected_character_revision = persisted.character_revision;
            previous = (total, level);
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED experience_awards_cross_consecutive_tibia_thresholds_without_losing_carry"
        );
        Ok(())
    })
}

#[test]
fn experience_awards_refuse_invalid_reward_bindings_without_writing() -> TestResult {
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_c14_invalid_reward", false, false)
            .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let (controller, _) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(controller.active().ok_or("active generation")?);
        let mut admitted = deps.admitted;
        Box::pin(owner.admit_progression_session(&mut admitted)).await;
        let session = admitted.game_session_id;
        let binding = owner
            .progression_binding(session)
            .ok_or("progression binding")?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("session fence")?;
        let before = h
            .root
            .read_character_progression(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("initial progression")?;
        for (occurrence, wrong_policy) in [(91, false), (92, true)] {
            let mut award = ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(occurrence))
                    .map_err(debug)?,
                amount: ExactI64::new(100),
                context: binding.context.clone(),
                policy_revision: binding.policy_revision.clone(),
                reward_revision: "foreign-reward".into(),
                policy: binding.policy.clone(),
            };
            if wrong_policy {
                award
                    .policy
                    .reward_revision
                    .clone_from(&award.reward_revision);
            }
            let result = h
                .root
                .commit_character_experience(&authority, &h.node, fence, award)
                .await;
            assert!(
                matches!(
                    (wrong_policy, &result),
                    (false, Err(CharacterProgressionError::InvalidInput))
                        | (
                            true,
                            Err(CharacterProgressionError::ProgressionContextMismatch)
                        )
                ),
                "unexpected denial for occurrence {occurrence}: {result:?}"
            );
            assert_eq!(
                h.root
                    .read_character_progression(&authority, fence.character_id)
                    .await
                    .map_err(debug)?,
                Some(before.clone())
            );
            let known: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_known_spells")
                .fetch_one(&h.pool)
                .await?;
            assert_eq!(known, 0);
            let receipts: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_character_xp_receipts")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(receipts, 0);
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED experience_awards_refuse_invalid_reward_bindings_without_writing"
        );
        Ok(())
    })
}
