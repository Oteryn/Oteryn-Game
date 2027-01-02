use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::{
    connection::{FreshAdmissionAuthority, join_stage},
    fixture_checkout,
};
use std::future::{Future, poll_fn};
use std::task::Poll;
use std::time::Duration;
use tokio::time::Instant;

#[test]
fn grizzly_callback_lookup_keeps_the_spell_lane_outside_the_holder_wait() {
    let source = include_str!(
        "../../../../dispatch-quests/src/gameplay_transport/grizzly_boss/cleanup.rs"
    );
    let (_, retry) = source
        .split_once("pub async fn retry_grizzly_lookup(")
        .unwrap_or_default();
    let (retry, _) = retry
        .split_once("impl<H: QuestHost> QuestOwner")
        .unwrap_or_default();
    let (_, retry_step) = retry.split_once(".retry_unavailable(").unwrap_or_default();
    assert!(retry_step.contains("let Some(_lookup_permit) = acquire().await"));
    assert!(retry_step.contains("lookup()"));
    let (_, cold_lookup) = source
        .split_once("checked.contains(&session)")
        .unwrap_or_default();
    let (before_lookup, _) = cold_lookup
        .split_once(".pending_grizzly_boss_entry_for_session(")
        .unwrap_or_default();
    let (before_retry, retry_call) = before_lookup.split_once("retry_grizzly_lookup(").unwrap_or_default();
    assert!(!before_retry.contains(".optional_spell_lane_permit()"));
    assert!(retry_call.contains("async || self.host.optional_spell_lane_permit().await"));
}

#[test]
fn fresh_quest_callback_admission_retries_busy_grizzly_lookup_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::item_look_fixtures::large_stack(|| {
        run(async |admin| {
            let harness = Harness::create_with_admission_seed(
                admin,
                "quest_callback_admission_retry",
                true,
                false,
            )
            .await?;
            prepare_current_session(&harness).await?;
            let result = {
                let seal = harness.recovery.seal_current().map_err(debug)?;
                let authority = harness
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let dependencies = Dependencies::new()?;
                let owner = dependencies.owner(&harness, &authority);
                let mut admitted = dependencies.admitted;
                assert!(!owner.has_pending_quest_callback(admitted.game_session_id));
                let holder =
                    fixture_checkout(harness.root.checkout_semantic_pass()).map_err(debug)?;
                eprintln!(
                    "PG_EXECUTED fresh_quest_callback_admission_retries_busy_grizzly_lookup_postgres: holder occupied"
                );
                let mut preparation = std::pin::pin!(join_stage(
                    Some(Instant::now() + Duration::from_secs(3)),
                    owner.prepare_quest_callback_resume(&mut admitted),
                ));
                let first =
                    poll_fn(|context| Poll::Ready(preparation.as_mut().poll(context))).await;
                let queued = harness.root.has_holder_waiter();
                let lane_free = owner.spell_lane.try_acquire_unparked().is_some();
                holder
                    .run(|_, _| Box::pin(async { Ok(()) }))
                    .await
                    .map_err(debug)?;
                let playable = match first {
                    Poll::Ready(result) => result,
                    Poll::Pending => preparation.await,
                };
                (first, queued, lane_free, playable)
            };
            harness.cleanup().await?;
            let (first, queued, lane_free, playable) = result;
            assert!(
                first.is_pending() && queued,
                "fresh admission did not join the holder queue for the Grizzly lookup: {first:?}"
            );
            assert!(lane_free, "holder wait must not reserve the spell lane");
            assert_eq!(playable, Some(true), "fresh admission must be playable");
            Ok(())
        })
    });
    if result.is_ok() {
        eprintln!("PG_CASE_RAN quest_callback_admission_retry {}", started.elapsed().as_millis());
    }
    result
}

/// A holder that is never returned ends the callback step at the join window.
#[test]
fn quest_callback_admission_ends_with_its_window_on_a_kept_holder_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| run(kept_holder_callback_stage))
}

async fn kept_holder_callback_stage(admin: String) -> TestResult {
    let harness =
        Harness::create_with_admission_seed(admin, "quest_callback_kept_holder", true, false)
            .await?;
    prepare_current_session(&harness).await?;
    let result = {
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&harness, &authority);
        let mut admitted = deps.admitted;
        let holder = fixture_checkout(harness.root.checkout_semantic_pass()).map_err(debug)?;
        eprintln!(
            "PG_EXECUTED quest_callback_admission_ends_with_its_window_on_a_kept_holder_postgres: holder occupied"
        );
        let window = Duration::from_secs(1);
        let started = Instant::now();
        let playable = join_stage(
            Some(started + window),
            owner.prepare_quest_callback_resume(&mut admitted),
        )
        .await;
        let elapsed = started.elapsed();
        holder
            .run(|_, _| Box::pin(async { Ok(()) }))
            .await
            .map_err(debug)?;
        (playable, elapsed >= window / 2, elapsed < window * 3)
    };
    harness.cleanup().await?;
    assert_eq!(
        result,
        (Some(false), true, true),
        "(playable, waited, ended with the window)"
    );
    Ok(())
}

/// The `sessions` stage of a join reads the speaker through the same holder. A holder that is busy
/// when the stage starts is waited for inside the join window, not turned into a disconnect.
/// This was already so before the background passes stopped starving a join: it pins the wait that
/// fix relies on and does not reproduce the starvation itself.
#[test]
fn join_sessions_stage_retries_a_busy_holder_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| run(busy_sessions_stage))
}

async fn busy_sessions_stage(admin: String) -> TestResult {
    let harness =
        Harness::create_with_admission_seed(admin, "join_sessions_retry", true, false).await?;
    prepare_current_session(&harness).await?;
    let result = {
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&harness, &authority);
        deps.initialize(&owner).await;
        assert!(!owner.states.chat.knows(deps.admitted.game_session_id));
        harness.root.await_ready().await?;
        let holder = fixture_checkout(harness.root.checkout_semantic_pass()).map_err(debug)?;
        eprintln!("PG_EXECUTED join_sessions_stage_retries_a_busy_holder_postgres: holder occupied");
        let mut stage = std::pin::pin!(join_stage(
            Some(Instant::now() + Duration::from_secs(3)),
            owner.prepare_snapshot_chat(deps.actor, deps.admitted, true, true),
        ));
        let first = poll_fn(|context| Poll::Ready(stage.as_mut().poll(context))).await;
        let pending = first.is_pending();
        holder
            .run(|_, _| Box::pin(async { Ok(()) }))
            .await
            .map_err(debug)?;
        let opened = match first {
            Poll::Ready(result) => result,
            Poll::Pending => stage.await,
        };
        let known = owner.states.chat.knows(deps.admitted.game_session_id);
        (pending, matches!(opened, Some(Ok(_))), known)
    };
    harness.cleanup().await?;
    assert_eq!(result, (true, true, true), "(waited, opened, known)");
    Ok(())
}

#[test]
fn callback_resume_refusal_names_its_step_and_a_spent_window() {
    use crate::gameplay_transport::callback_resume_refusal;
    assert_eq!(
        callback_resume_refusal("grizzly_boss", true),
        "event=quest_callback_resume_refused step=grizzly_boss reason=join_window_spent"
    );
    assert_eq!(
        callback_resume_refusal("session_fence", false),
        "event=quest_callback_resume_refused step=session_fence reason=refused"
    );
}

#[test]
fn grizzly_input_probe_deadline_reports_join_unavailable() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| run(blocked_grizzly_join))
}

async fn blocked_grizzly_join(admin: String) -> TestResult {
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted_by};
    use oteryn_protocol_oteryn::{FoundationProtocolError, decode_protocol_error};

    let harness =
        Harness::create_with_admission_seed(admin, "grizzly_probe_deadline", false, false).await?;
    prepare_current_session(&harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(&harness, &authority);
    deps.initialize(&owner).await;

    let mut blocker = harness.pool.begin().await?;
    sqlx::query("LOCK TABLE game_character_grizzly_boss_entries IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *blocker)
        .await?;
    let (mut server, mut client) = tokio::io::duplex(4096);
    let deadline = Instant::now() + Duration::from_secs(8);
    let serving = async {
        let end = serve_admitted_by(
            &mut server,
            deps.admitted,
            &owner,
            IDLE_LIVENESS,
            Some(deadline),
        )
        .await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let blocked = async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_locks
                  WHERE relation='game_character_grizzly_boss_entries'::regclass
                    AND NOT granted AND mode='AccessShareLock')",
            )
            .fetch_one(&harness.pool)
            .await?;
            if waiting {
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::try_join!(serving, blocked)
    })
    .await??;
    let frame = tokio::time::timeout(
        Duration::from_secs(2),
        super::item_look_fixtures::read_frame(&mut client),
    )
    .await??;
    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
    assert_eq!(envelope.message_type(), MessageType::ProtocolError);
    assert_eq!(
        decode_protocol_error(envelope.payload())
            .map_err(debug)?
            .error_code,
        FoundationProtocolError::SessionJoinUnavailable.code(),
    );
    blocker.rollback().await?;
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}
