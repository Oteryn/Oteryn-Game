use super::{
    Harness, Scenario, StepDirection, StepDisposition, TestResult, debug, field_scenario,
    large_stack, player_health, run,
};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::{
    ComposedFreshAdmission, actor_spell::field_step_ingress::FIELD_STEP_READ,
};
use std::{cell::Cell, sync::Arc, time::Duration};
use tokio::sync::Notify;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Contention {
    Tile,
    PeerPosition,
    Lane,
}

#[test]
fn field_step_tile_sql_wait_leaves_peer_position_available() -> TestResult {
    scenario(Contention::Tile)
}

#[test]
fn field_step_recollects_after_a_contended_peer_position_reader() -> TestResult {
    scenario(Contention::PeerPosition)
}

#[test]
fn field_step_ends_while_other_owners_keep_taking_the_lane() -> TestResult {
    scenario(Contention::Lane)
}

fn scenario(contention: Contention) -> TestResult {
    large_stack(move || {
        run(async move |admin| {
            field_scenario(
                admin,
                3188,
                1,
                2118,
                true,
                false,
                false,
                Scenario::StepContention(contention),
            )
            .await
        })
    })
}

pub(super) async fn assert_peer_position_available(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    creator: GameSessionId,
    damage: u32,
    contention: Contention,
) -> TestResult {
    let peer = owner
        .states
        .spell_states
        .lock()
        .await
        .actors
        .iter()
        .find(|(_, session, _)| *session == creator)
        .map(|(actor, _, _)| *actor)
        .ok_or("field creator")?;
    let before = player_health(owner, actor, session).await?;
    let step = owner.ordinary_paced_step(actor, session, StepDirection::West, None, None);
    let outcome = if matches!(contention, Contention::Lane) {
        // A lane owner passes at every turn of the step's task, as creature work does.
        let passing = async {
            loop {
                drop(owner.spell_lane.try_acquire());
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), async {
            tokio::select! {
                outcome = step => outcome,
                () = passing => unreachable!("the passing owner never ends"),
            }
        })
        .await?
    } else if matches!(contention, Contention::Tile) {
        let mut blocker = h.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        sqlx::query("LOCK TABLE game_item_ground_locations IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *blocker)
            .await?;
        let observe = async {
            loop {
                let blocked: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE NOT granted AND $1=ANY(pg_blocking_pids(pid)))",
                )
                .bind(pid)
                .fetch_one(&mut *blocker)
                .await?;
                if blocked {
                    break;
                }
                tokio::task::yield_now().await;
            }
            let mut position = std::pin::pin!(owner.observe_actor_position(peer));
            let first = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(std::future::Future::poll(position.as_mut(), cx))
            })
            .await;
            assert!(matches!(first, std::task::Poll::Ready(Some(_))));
            blocker.rollback().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (outcome, observed) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(step, observe)
        })
        .await?;
        observed?;
        outcome
    } else {
        let arrived = Arc::new(Notify::new());
        let resume = Arc::new(Notify::new());
        let step = FIELD_STEP_READ.scope(
            Cell::new(Some((Arc::clone(&arrived), Arc::clone(&resume)))),
            step,
        );
        tokio::pin!(step);
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::select! {
                () = arrived.notified() => {}
                result = &mut step => return Err(format!(
                    "STEP ended before its detached tile read: {result:?}"
                ).into()),
            }
            let runtime = owner.runtime.lock().await;
            let peer_position = runtime.read_actor_position(peer).map_err(debug)?;
            resume.notify_one();
            let first = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(std::future::Future::poll(step.as_mut(), cx))
            })
            .await;
            assert!(
                first.is_pending(),
                "STEP ended while the peer kept runtime: {first:?}"
            );
            assert_eq!(
                runtime.read_actor_position(peer).map_err(debug)?,
                peer_position
            );
            drop(runtime);
            Ok::<_, Box<dyn std::error::Error>>(step.await)
        })
        .await??
    };
    assert_eq!(outcome.0.disposition, StepDisposition::Moved);
    assert_eq!(player_health(owner, actor, session).await?, before - damage);
    Ok(())
}
