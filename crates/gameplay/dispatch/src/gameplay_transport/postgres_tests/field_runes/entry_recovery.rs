use super::{
    Harness, Scenario, StepDirection, StepDisposition, TestResult, debug, field_scenario,
    large_stack, player_health, run,
};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::{
    ComposedFreshAdmission, actor_spell::player_field::FIELD_RESTAGE_BUSY_LANE,
    field_removal::faults,
};
use std::time::Duration;

#[test]
fn field_runes_parked_entry_retries_contended_replacement() -> TestResult {
    replacement::<false>()
}

#[test]
fn field_runes_parked_entry_reproves_victim_after_replacement_insert_wait() -> TestResult {
    replacement::<true>()
}

fn replacement<const CHANGE_VICTIM: bool>() -> TestResult {
    large_stack(|| {
        run(async |admin| {
            field_scenario(
                admin,
                3188,
                1,
                2118,
                true,
                false,
                false,
                Scenario::EntryRecovery {
                    change_victim: CHANGE_VICTIM,
                },
            )
            .await
        })
    })
}

pub(super) async fn assert_replacement(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    damage: u32,
    change_victim: bool,
) -> TestResult {
    let before = player_health(owner, actor, session).await?;
    owner.root.await_ready().await?;
    let mut lost = faults::arm(faults::PLAYER, false);
    // STEP drains its publication through the lane, which would resolve the entry at once.
    // The busy-lane seam keeps the rolled-back entry parked for the retry below.
    let (step, _) = FIELD_RESTAGE_BUSY_LANE
        .scope(
            (),
            owner.ordinary_paced_step(actor, session, StepDirection::West, None, None),
        )
        .await;
    assert_eq!(step.disposition, StepDisposition::Moved);
    assert_eq!(lost.try_recv(), Ok(()), "the first field cycle rolled back");
    let position = owner
        .observe_actor_position(actor)
        .await
        .ok_or("STEP position")?;
    assert_eq!(player_health(owner, actor, session).await?, before);

    let mut blocker = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_player_field_cycles IN SHARE MODE")
        .execute(&mut *blocker)
        .await?;
    let retry = owner.queued_spell_lane();
    tokio::pin!(retry);
    let waiting = async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE relation = 'game_player_field_cycles'::regclass
                    AND mode = 'RowExclusiveLock' AND NOT granted)",
            )
            .fetch_one(&mut *blocker)
            .await?;
            if blocked {
                return Ok::<_, sqlx::Error>(());
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        result = &mut retry => {
            assert!(result.is_err());
            return Err("recovery ended before its replacement INSERT".into());
        }
        result = tokio::time::timeout(Duration::from_secs(2), waiting) => result??,
    }
    assert_eq!(owner.observe_actor_position(actor).await, Some(position));
    assert_eq!(player_health(owner, actor, session).await?, before);
    if change_victim {
        {
            let runtime = owner.runtime.try_lock().map_err(debug)?;
            let mut states = owner.states.spell_states.try_lock().map_err(debug)?;
            states
                .get_mut(&runtime, actor, session)
                .ok_or("retained victim")?
                .advance_batch_revision()
                .map_err(debug)?;
        }
        blocker.rollback().await?;
        assert!(retry.await.is_err(), "stale replacement may not commit");
    } else {
        assert!(
            retry.await.is_err(),
            "the locked replacement must remain unresolved"
        );
        blocker.rollback().await?;
    }
    drop(owner.spell_lane_permit().await?);

    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_player_field_cycles")
        .fetch_one(&h.pool)
        .await?;
    let (expected_health, expected_count) = if change_victim {
        (before, 0)
    } else {
        (before - damage, 1)
    };
    assert_eq!(player_health(owner, actor, session).await?, expected_health);
    assert_eq!(count, expected_count);
    assert_eq!(owner.observe_actor_position(actor).await, Some(position));
    Ok(())
}
