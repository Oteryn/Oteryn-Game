use super::fixture::{Harness, debug, fence, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{TestResult, prepare_current_session};
use crate::durability::character_build::BuildOccurrence;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::fresh_admission::FreshAdmissionStore;

#[test]
fn hunting_stamina_rejects_invalid_minutes_without_changing_progression() -> TestResult {
    rejected_write(
        false,
        "hunting_stamina_rejects_invalid_minutes_without_changing_progression",
    )
}

#[test]
fn hunting_stamina_rejects_stale_lease_without_changing_progression() -> TestResult {
    rejected_write(
        true,
        "hunting_stamina_rejects_stale_lease_without_changing_progression",
    )
}

fn rejected_write(stale: bool, name: &'static str) -> TestResult {
    run_async(async move |admin| {
        let tag = if stale {
            "c15_stale_lease"
        } else {
            "c15_invalid_minutes"
        };
        let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
        prepare_current_session(&h).await?;
        {
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let current = FreshAdmissionStore::from_root(h.root.clone())
                .current_session(fence(1)?.game_session_id)
                .await?;
            let item = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
            let before = h
                .root
                .read_current_character(&authority, item.character_id)
                .await
                .map_err(debug)?;
            let minutes = h
                .root
                .read_hunting_stamina(&authority, item.character_id)
                .await?;
            assert_eq!(minutes, 2520);
            let fence = CurrentCharacterGameplayFence {
                character_id: item.character_id,
                game_session_id: item.game_session_id,
                connection_generation: item.connection_generation,
                character_lease_generation: if stale {
                    item.character_lease_generation
                        .checked_sub(1)
                        .ok_or("predecessor lease")?
                } else {
                    item.character_lease_generation
                },
                runtime_scope: item.runtime_scope,
                scope_ownership_generation: item.scope_ownership_generation,
                expected_character_revision: before.revision,
            };
            let occurrence = BuildOccurrence::from_bytes(id(200))?;
            let after_minutes = if stale { minutes - 2 } else { minutes };
            let denied = h
                .root
                .commit_hunting_stamina(
                    &authority,
                    &h.node,
                    fence,
                    occurrence,
                    (minutes, after_minutes),
                )
                .await;
            assert!(
                matches!(
                    (stale, &denied),
                    (true, Err(CharacterProgressionError::AuthorityRejected))
                        | (false, Err(CharacterProgressionError::InvalidInput))
                ),
                "unexpected stamina write outcome: {denied:?}"
            );
            let after = h
                .root
                .read_current_character(&authority, item.character_id)
                .await
                .map_err(debug)?;
            assert_eq!(after.revision, before.revision);
            assert_eq!(
                h.root
                    .read_character_progression(&authority, item.character_id)
                    .await?
                    .ok_or("seeded progression")?
                    .total_experience
                    .get(),
                1000,
            );
            assert_eq!(
                h.root
                    .read_hunting_stamina(&authority, item.character_id)
                    .await?,
                minutes
            );
            let receipts: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_build_receipts
                 WHERE build_occurrence_id=encode($1,'hex')::uuid",
            )
            .bind(occurrence.as_bytes().as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(receipts, 0);
        }
        h.cleanup().await?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}
