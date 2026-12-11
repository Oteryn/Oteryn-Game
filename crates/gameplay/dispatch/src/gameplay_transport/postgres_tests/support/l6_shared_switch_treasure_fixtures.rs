use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug},
};

use oteryn_gameplay_quests::quest::world_callbacks::Position;

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    trigger: Position,
    name: &str,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    let version: String = sqlx::query_scalar("SELECT current_setting('server_version')")
        .fetch_one(&h.pool)
        .await?;
    eprintln!("POSTGRES_DATABASE_READY l6_switch_treasure version={version}");
    let before = snapshot(h).await?;
    super::l6_shared_switch_timers_fixtures::exercise(owner, admitted, h, trigger, name).await?;
    if let Ok(Some(fence)) = owner.current_quest_fence(admitted.game_session_id).await {
        let mut different_actor = actor.placement_identity();
        different_actor[15] ^= 1;
        if owner.root.has_ready_demand() {
            owner.root.maintain_ready_once().await?;
        }
        assert!(
            owner
                .root
                .read_due_quest_timers(owner.character, owner.holder, fence, different_actor)
                .await?
                .is_empty(),
            "source eligibility must filter the original actor before the bounded batch limit"
        );
    }
    if name.contains("-offline-") {
        owner
            .runtime
            .lock()
            .await
            .remove_test_actor(actor)
            .map_err(debug)?;
    }
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("timer clock")?;
    if owner.root.has_ready_demand() {
        owner.root.maintain_ready_once().await?;
    }
    if name.contains("-background-") {
        let foreground = owner.root.foreground_demand()?;
        tokio::time::sleep(crate::durability::ROOT_RECOVERY_WINDOW).await;
        // Register the waiter after the preference window so its own ticket
        // is still live when the scheduler tries to take the holder.
        let waiter = owner.root.holder_waiter().ok_or("foreground waiter")?;
        owner.root.await_ready().await?;
        let ((), acquired) = crate::durability::DurabilityRoot::with_background_holder(
            owner.root.with_background_operation_progress(
                owner.drain_quest_timers(actor, admitted.game_session_id),
            ),
        )
        .await;
        assert!(
            acquired,
            "the expired timer must get a turn ahead of the queued foreground"
        );

        // A bounded background turn can lose its grant between discovery and commit.
        // Serve the queued foreground owner before the next scheduler turn.
        owner.root.await_ready().await?;
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?
            .run(|_, _| Box::pin(async { Ok(()) }))
            .await?;
        drop((waiter, foreground));
        // Each scheduler turn has a fresh grant. A refused commit leaves the timer due
        // even when the holder is already idle and no readiness demand was registered.
        tokio::time::timeout(crate::durability::ROOT_RECOVERY_WINDOW, async {
            loop {
                let observed: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_quest_timer_observations
                     WHERE game_session_id=encode($1,'hex')::uuid)",
                )
                .bind(admitted.game_session_id.as_bytes().as_slice())
                .fetch_one(&h.pool)
                .await?;
                if observed {
                    return Ok::<(), Box<dyn std::error::Error>>(());
                }
                owner.root.await_ready().await?;
                crate::durability::DurabilityRoot::with_background_holder(
                    owner.drain_quest_timers(actor, admitted.game_session_id),
                )
                .await;
            }
        })
        .await
        .map_err(|_| "background scheduler did not observe the expired quest timer")??;
        eprintln!("POSTGRES_CASE_EXECUTED background_expired_quest_timer");
    } else {
        owner.tick_timed_items().await;
    }
    let no_progress =
        name.contains("-fresh-") || name.contains("-offline-") || name.ends_with("12123");
    if no_progress {
        assert_eq!(
            snapshot(h).await?,
            before,
            "future, absent original actor and Ashmunrah cannot grant personal progress"
        );
    } else {
        let (track, goal) = if name.ends_with("12121") {
            ("oteryn:quest-track/ancient-tombs/thalas-treasure", 1_i64)
        } else {
            ("oteryn:quest-track/ancient-tombs/diprath-treasure", 2_i64)
        };
        let value:i64=sqlx::query_scalar("SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),-1)").bind(track).fetch_one(&h.pool).await?;
        assert_eq!(
            value, goal,
            "actual expired lease and original live actor must advance exact source treasure progress"
        );
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_quest_receipts WHERE cause_kind='server_timer'",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            receipts, 1,
            "even repeated physical cycles award source personal progress once"
        );
    }
    let settled = snapshot(h).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("timer clock")?;
    if owner.root.has_ready_demand() {
        owner.root.maintain_ready_once().await?;
    }
    owner.tick_timed_items().await;
    assert_eq!(
        snapshot(h).await?,
        settled,
        "replaying a due owner pass never repeats personal progress"
    );
    Ok(())
}

async fn snapshot(h: &Harness) -> TestResult<(Vec<serde_json::Value>, Vec<serde_json::Value>)> {
    Ok((sqlx::query_scalar("SELECT to_jsonb(t) FROM game_character_quest_tracks t ORDER BY character_id,track_key").fetch_all(&h.pool).await?,sqlx::query_scalar("SELECT to_jsonb(r) FROM game_character_quest_receipts r ORDER BY character_id,committed_character_revision").fetch_all(&h.pool).await?))
}
