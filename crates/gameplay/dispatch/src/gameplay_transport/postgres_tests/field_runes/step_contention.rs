use super::{
    Harness, Scenario, StepDirection, StepDisposition, TestResult, debug, field_scenario,
    large_stack, player_health, run,
};
use crate::durability::DB_PASS_DEADLINE;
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
    QueuedOwner,
    QueuedOwnerSlowRead,
}

#[test]
fn field_step_tile_sql_wait_leaves_peer_position_available() -> TestResult {
    large_stack(|| scenario(Contention::Tile))
}

#[test]
fn field_step_recollects_after_a_contended_peer_position_reader() -> TestResult {
    large_stack(|| scenario(Contention::PeerPosition))
}

#[test]
fn field_step_ends_while_other_owners_keep_taking_the_lane() -> TestResult {
    large_stack(|| scenario(Contention::Lane))
}

#[test]
fn a_repeated_field_read_gives_the_lane_to_a_queued_owner_after_one_read() -> TestResult {
    large_stack(|| scenario(Contention::QueuedOwner))
}

#[test]
fn a_stuck_field_read_gives_up_the_lane_at_the_pass_deadline() -> TestResult {
    large_stack(|| scenario(Contention::QueuedOwnerSlowRead))
}

fn scenario(contention: Contention) -> TestResult {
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
    } else if matches!(
        contention,
        Contention::QueuedOwner | Contention::QueuedOwnerSlowRead
    ) {
        let arrived = Arc::new(Notify::new());
        let resume = Arc::new(Notify::new());
        let step = FIELD_STEP_READ.scope(
            Cell::new(Some((Arc::clone(&arrived), Arc::clone(&resume)))),
            step,
        );
        let queue = async {
            arrived.notified().await;
            // Overtake the first read, so that the step repeats it and keeps the lane.
            drop(
                owner
                    .spell_lane
                    .try_acquire()
                    .ok_or("lane after a first read")?,
            );
            let mut blocker = h.pool.begin().await?;
            let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                .fetch_one(&mut *blocker)
                .await?;
            // Queue the table lock behind the first read; the repeated one then waits for it.
            let lock =
                sqlx::query("LOCK TABLE game_item_ground_locations IN ACCESS EXCLUSIVE MODE")
                    .execute(&mut *blocker);
            let release = async {
                loop {
                    let waits: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE NOT granted AND pid=$1)",
                    )
                    .bind(pid)
                    .fetch_one(&h.pool)
                    .await?;
                    if waits {
                        resume.notify_one();
                        return Ok::<_, sqlx::Error>(());
                    }
                    tokio::task::yield_now().await;
                }
            };
            tokio::try_join!(lock, release)?;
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
            // The repeated read cannot publish while another owner has the runtime.
            let runtime = owner.runtime.lock().await;
            let before = runtime.read_actor_position(actor).map_err(debug)?;
            let mut queued = std::pin::pin!(owner.spell_lane.acquire());
            let first = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(std::future::Future::poll(queued.as_mut(), cx))
            })
            .await;
            assert!(
                first.is_pending(),
                "the repeated read did not keep the lane"
            );
            let waited = std::time::Instant::now();
            let lane = if matches!(contention, Contention::QueuedOwnerSlowRead) {
                // The table stays locked: only a deadline can end the read, at most that of its pass.
                let lane = queued.await.map_err(|_| "queued lane owner")?;
                let waited = waited.elapsed();
                assert!(
                    waited <= DB_PASS_DEADLINE + Duration::from_millis(500),
                    "a queued owner waited {waited:?} for one field read"
                );
                blocker.rollback().await?;
                lane
            } else {
                blocker.rollback().await?;
                queued.await.map_err(|_| "queued lane owner")?
            };
            println!("LANE_WAIT {contention:?} {:?}", waited.elapsed());
            assert_eq!(runtime.read_actor_position(actor).map_err(debug)?, before);
            drop((lane, runtime));
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (outcome, queued) =
            tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(step, queue) })
                .await?;
        queued?;
        if matches!(contention, Contention::QueuedOwnerSlowRead) {
            // The stuck read refuses this one step. It moved nothing, so the walk repeats it.
            assert_ne!(outcome.0.disposition, StepDisposition::Moved);
            assert_eq!(player_health(owner, actor, session).await?, before);
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    let again = owner
                        .ordinary_paced_step(actor, session, StepDirection::West, None, None)
                        .await;
                    if again.0.disposition == StepDisposition::Moved {
                        break again;
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await?
        } else {
            outcome
        }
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
