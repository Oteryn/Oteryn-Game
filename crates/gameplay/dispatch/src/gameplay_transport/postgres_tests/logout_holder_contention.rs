use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::loop_monster_fixtures::fixture::dependencies;
use super::{Dependencies, TestResult, maintain_ready, prepare_current_session, track};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{GameSessionState, WorldId};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{GraceExpiryResult, LogoutReply};
use crate::gameplay_transport::{
    COMMAND_HOLDER_WINDOW, FenceHold, ReleaseAttempt, TerminalRelease, item_fence_of,
};
use oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1;
use oteryn_protocol_oteryn::logout::LogoutResult;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::task::Poll;
use tokio::time::error::Elapsed;

fn run_case(body: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static) -> TestResult {
    run_async(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "logout_holder", true, false).await?;
        let result = body(&harness).await;
        let cleanup = harness.cleanup().await;
        result.and(cleanup)
    })
}

async fn wait_for_blocked_pass(harness: &Harness, blocker_pid: i32) -> TestResult {
    tokio::time::timeout(COMMAND_HOLDER_WINDOW, async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity \
                 WHERE datname = current_database() AND $1 = ANY(pg_blocking_pids(pid)))",
            )
            .bind(blocker_pid)
            .fetch_one(&harness.pool)
            .await?;
            if waiting {
                return Ok(());
            }
        }
    })
    .await?
}

/// Drive the holder deadline while PostgreSQL is still blocked. Leave a quarter of the
/// existing logout window for the foreground owner to acquire the returned holder.
async fn pass_released<F: Future>(pass: F) -> Result<F::Output, Elapsed> {
    tokio::time::pause();
    let result = tokio::time::timeout(COMMAND_HOLDER_WINDOW * 3 / 4, pass).await;
    tokio::time::resume();
    result
}

async fn assert_terminal(harness: &Harness, deps: &Dependencies) -> TestResult {
    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let (row, _) = store
        .current_session_at(deps.admitted.game_session_id)
        .await?;
    assert_eq!(row.session_state(), GameSessionState::Terminal);
    assert!(
        deps.runtime
            .lock()
            .await
            .player_control_facts(deps.actor, deps.admitted.game_session_id)
            .is_err()
    );
    Ok(())
}

#[test]
fn plain_logout_during_monster_profile_cycle_completes() -> TestResult {
    run_case(async |harness| {
        prepare_current_session(harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
        let active = controller.active().ok_or("active generation")?;
        let (deps, _) = dependencies(active, &pin)?;
        let mut owner = deps.owner(harness, &authority);
        owner.active_generation = Some(active);
        // This combat fixture does not bind the durable training formula.
        std::sync::Arc::get_mut(&mut owner.states)
            .ok_or("isolated Channel state")?
            .training
            .config = None;
        owner.movement_cells = deps.room.movement_cells().into();
        owner.clock_origin -= std::time::Duration::from_secs(10);
        deps.initialize(&owner).await;
        deps.bind_current_lease(&owner).await?;
        track(&owner, &deps)?;
        let mut admitted = deps.admitted;
        let store = FreshAdmissionStore::from_root(harness.root.clone());
        let (current, _) = store.current_session_at(admitted.game_session_id).await?;
        admitted.item_fence = Some(item_fence_of(current).ok_or("session item fence")?);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[CAPABILITY_BOSS_ENCOUNTER_V1],
        )
        .ok_or("boss encounter capability")?;
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_BOSS_ENCOUNTER_V1)
        );

        let mut blocker = harness.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        sqlx::query(
            "SELECT pg_advisory_xact_lock(hashtextextended(encode($1,'hex') || encode($2,'hex'), 33))",
        )
        .bind(deps.admitted.world_id.as_bytes().as_slice())
        .bind(deps.admitted.channel_id.as_bytes().as_slice())
        .execute(&mut *blocker)
        .await?;
        let mut cycle = pin!(owner.drain_monster_melee());
        tokio::select! {
            () = &mut cycle => return Err("profile cycle never reached its Item lock".into()),
            ready = wait_for_blocked_pass(harness, pid) => ready?,
        }
        assert!(!harness.root.is_ready());
        assert!(deps.runtime.try_lock().is_err());
        // The connection is its own holder owner: it must not inherit the no-wait scope of
        // the profile pass that this task also polls.
        let mut logout = pin!(crate::durability::DurabilityRoot::with_holder_owner(
            async {
                owner.note_activity_input(admitted).await?;
                Ok::<_, crate::durability::DurabilityError>(
                    owner.logout_activity_command(admitted, 1).await,
                )
            }
        ));
        assert!(
            poll_fn(|cx| Poll::Ready(logout.as_mut().poll(cx)))
                .await
                .is_pending()
        );
        assert!(
            pass_released(cycle.as_mut()).await.is_ok(),
            "monster profile pass kept its holder beyond the logout budget"
        );
        assert!(
            deps.runtime.try_lock().is_ok(),
            "profile pass kept the runtime lock"
        );
        blocker.rollback().await?;
        maintain_ready(&harness.root).await?;
        let reply = match logout.await {
            // The root had only the last quarter of the window to come back, in real time. On a
            // slow host the player hears that it is busy and presses again.
            Err(error) if error.is_holder_unavailable() => {
                crate::durability::DurabilityRoot::with_holder_owner(async {
                    owner.note_activity_input(admitted).await?;
                    Ok::<_, crate::durability::DurabilityError>(
                        owner.logout_activity_command(admitted, 2).await,
                    )
                })
                .await?
            }
            reply => reply?,
        };
        assert_eq!(reply, LogoutReply::Result(LogoutResult::Accepted));
        assert_terminal(harness, &deps).await
    })
}

#[test]
fn logout_release_not_blocked_by_scope_assignment() -> TestResult {
    run_case(async |harness| {
        prepare_current_session(harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(harness, &authority);
        deps.initialize(&owner).await;
        deps.bind_current_lease(&owner).await?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        track(&owner, &deps)?;
        let (actor, binding) = owner.logout_preflight(deps.admitted).await.map_err(debug)?;
        let release = TerminalRelease::Logout(binding.transport);
        let token = release
            .fence(&mut *deps.runtime.lock().await)
            .map_err(debug)?;
        let mut hold = FenceHold::new(deps.admitted.game_session_id, token);
        let store = FreshAdmissionStore::from_root(harness.root.clone());

        let mut blocker = harness.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        sqlx::query("SELECT writer_id FROM game_runtime_scope_assignment_writer WHERE writer_id = 1 FOR UPDATE")
            .execute(&mut *blocker)
            .await?;
        let mut assignment = pin!(
            harness
                .root
                .read_runtime_scope_assignment(actor.runtime_scope())
        );
        tokio::select! {
            result = &mut assignment => return Err(format!("assignment read never waited on the writer: {result:?}").into()),
            ready = wait_for_blocked_pass(harness, pid) => ready?,
        }
        let mut death = None;
        let mut kills = None;
        let mut logout = pin!(owner.release_attempt(
            &deps.admitted,
            &store,
            release,
            &mut hold,
            &mut death,
            &mut kills
        ));
        assert!(
            poll_fn(|cx| Poll::Ready(logout.as_mut().poll(cx)))
                .await
                .is_pending()
        );
        assert!(
            matches!(
                pass_released(assignment.as_mut()).await,
                Ok(Err(
                    crate::durability::runtime_scope_assignment::AssignmentError::Unavailable(
                        crate::durability::DurabilityError::RootPassDeadlineExceeded
                    )
                ))
            ),
            "scope assignment read kept its holder beyond the logout budget"
        );
        blocker.rollback().await?;
        maintain_ready(&harness.root).await?;
        assert!(matches!(
            logout.await,
            ReleaseAttempt::Done(GraceExpiryResult::Released)
        ));
        assert_terminal(harness, &deps).await
    })
}

/// A pass that keeps the holder longer than one command window delays the combat-lock read of a
/// logout; it does not refuse it.
#[test]
fn logout_lock_refresh_outlasts_one_command_window() -> TestResult {
    run_case(async |harness| {
        prepare_current_session(harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(harness, &authority);
        deps.initialize(&owner).await;
        deps.bind_current_lease(&owner).await?;
        track(&owner, &deps)?;

        harness.root.await_ready().await?;
        let held = crate::gameplay_transport::fixture_checkout(harness.root.checkout_ready())
            .map_err(debug)?;
        let released_after = COMMAND_HOLDER_WINDOW * 3 / 2;
        let started = tokio::time::Instant::now();
        let (refreshed, ()) = tokio::join!(
            crate::durability::DurabilityRoot::with_holder_owner(
                owner.refresh_pvp_locks_for_logout(deps.actor, deps.admitted.game_session_id)
            ),
            async {
                tokio::time::sleep_until(started + released_after).await;
                drop(held);
            }
        );
        refreshed?;
        assert!(started.elapsed() >= released_after);
        Ok(())
    })
}
