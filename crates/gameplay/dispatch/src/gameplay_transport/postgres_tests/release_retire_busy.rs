//! A busy advisory read cannot invalidate the exact terminal actor's scoped absence.
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session, track};
use crate::durability::DurabilityRoot;
use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};
use crate::foundation::GameSessionState;
use crate::gameplay_transport::connection::GraceExpiryResult;
use crate::gameplay_transport::logout::{DURABILITY_RETRY_BARRIER, RetryBarrier};
use crate::gameplay_transport::{
    COMMAND_HOLDER_WINDOW, HOLDER_TICKET_REGISTERED, canonical_uuid, fixture_checkout,
};
use std::cell::Cell;
use std::sync::Arc;
use tokio::sync::Notify;

#[test]
fn terminal_retirement_acknowledges_account_closure_after_busy_presence_read_postgres() -> TestResult
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "terminal_retire_busy", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        track(&owner, &deps)?;

        let session = deps.admitted.game_session_id;
        let controller = deps.admitted.controller.ok_or("controller")?;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        assert!(matches!(
            store
                .release_logout_session(
                    session,
                    &canonical_uuid(&controller.account_id),
                    controller.transport,
                )
                .await?,
            ExpiredLossReleaseV1::Released { .. },
        ));
        sqlx::query(
            "INSERT INTO game_account_closures(
                 account_id, termination_id, close_operation_id, lifecycle_generation,
                 close_generation, state, recovery_generation, closed_at)
             VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid,
                 encode($3,'hex')::uuid, 1, 1, 'CLOSING', 1, game_account_closure_now())",
        )
        .bind(controller.account_id.as_slice())
        .bind(id(191).as_slice())
        .bind(id(192).as_slice())
        .execute(&h.pool)
        .await?;

        let result = {
            let held = fixture_checkout(h.root.checkout_semantic_pass())?;
            let busy = RetryBarrier::default();
            let queued = Arc::new(Notify::new());
            let retire = DurabilityRoot::with_holder_owner(HOLDER_TICKET_REGISTERED.scope(
                queued.clone(),
                DURABILITY_RETRY_BARRIER.scope(
                    ("retire_session", Cell::new(Some(busy.clone()))),
                    owner.retire(session, deps.actor),
                ),
            ));
            tokio::pin!(retire);
            tokio::select! {
                result = &mut retire => return Err(format!("retired before the busy read: {result:?}").into()),
                () = busy.0.notified() => {}
            }
            // Exhaust the presence read's old command budget while it is paused
            // on a real busy checkout. Keep the holder through the ack's first try.
            tokio::time::pause();
            tokio::time::advance(COMMAND_HOLDER_WINDOW).await;
            tokio::time::resume();
            busy.1.notify_one();
            tokio::select! {
                result = &mut retire => return Err(format!("retired before waiting for the offline acknowledgement: {result:?}").into()),
                () = queued.notified() => {}
            }
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            retire.await
        };
        assert_eq!(result, GraceExpiryResult::Released);
        assert_eq!(
            store.current_session(session).await?.session_state(),
            GameSessionState::Terminal
        );
        assert!(
            !owner
                .runtime
                .lock()
                .await
                .contains_player_session(session)
                .map_err(debug)?
        );
        let acknowledged: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_closure_offline
             WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(session.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(acknowledged, 1);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
