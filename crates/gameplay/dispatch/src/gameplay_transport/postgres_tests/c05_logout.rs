use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::{
    fresh_admission::FreshAdmissionStore, spell_item_transaction::begin_spell_owner_transaction,
};
use crate::foundation::GameSessionState;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply,
};
use crate::gameplay_transport::loop_training::LOGOUT_TRAINING_FENCE_BARRIER;
use crate::gameplay_transport::COMMAND_HOLDER_WINDOW;
use oteryn_protocol_oteryn::{exiva, logout::LogoutResult};
use std::{sync::Arc, time::Duration};
use tokio::sync::Notify;

#[test]
fn c05_logout_waits_for_returning_holder_after_exiva_settings() -> TestResult {
    scenario(None)
}

#[test]
fn c05_logout_is_busy_when_durable_write_outlasts_release_budget() -> TestResult {
    scenario(Some(COMMAND_HOLDER_WINDOW + Duration::from_millis(100)))
}

fn scenario(write_hold: Option<Duration>) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("c05-logout", move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, "c05_logout", true, false).await?;
            prepare_current_session(&h).await?;
            h.seed_pvp_target().await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let world = super::fence(1)?.runtime_scope.world_id();
            let (generation, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            let deps = Dependencies::with_content(
                crate::foundation::ChannelContentPin::from_activation(
                    world,
                    pin.activation_sequence(),
                    pin.identity().server_artifact_digest(),
                    pin.identity().client_artifact_digest(),
                    pin.frame_binding().digest(),
                    pin.qualified_room().map_revision_digest(),
                    (2, 0, 7),
                ),
                pin.qualified_room().clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = generation.active();
            deps.initialize(&owner).await;
            owner
                .runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            let mut admitted = deps.admitted;
            let session = admitted.game_session_id;
            let store = FreshAdmissionStore::from_root(h.root.clone());
            admitted.item_fence =
                crate::gameplay_transport::item_fence_of(store.current_session(session).await?);
            // The logout PvP refresh requires the lease that a normal first entry binds.
            deps.bind_lease(admitted.item_fence.ok_or("item fence")?).await?;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[6, 7, exiva::CAPABILITY_EXIVA_SETTINGS_V1],
            )
            .ok_or("Exiva capability")?;
            owner.admit_loop_training(&mut admitted).await;
            assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
            let set_modes = exiva::Request::decode(&[0, 2]).ok_or("SetModes")?;
            assert_eq!(owner.exiva_settings(admitted, 1, set_modes).await, Some(vec![1]));
            let add_name = exiva::Request::decode(b"\x06Fixture Watcher").ok_or("AddName")?;
            assert_eq!(owner.exiva_settings(admitted, 2, add_name).await, Some(vec![1]));
            let list = exiva::Request::decode(&[5]).ok_or("List")?;
            let reply = owner.exiva_settings(admitted, 3, list).await.ok_or("List reply")?;
            assert_eq!(
                exiva::PlayerList::decode(&reply),
                Some(exiva::PlayerList {
                    modes: 2,
                    players: vec![(super::id(101), "Fixture Watcher".into())],
                }),
            );

            let barrier = Arc::new((Notify::new(), Notify::new()));
            let reply = {
                let logout = LOGOUT_TRAINING_FENCE_BARRIER.scope(
                    Arc::clone(&barrier),
                    owner.logout_command(admitted, 4),
                );
                tokio::pin!(logout);
                tokio::select! {
                    reply = &mut logout => {
                        return Err(format!("logout ended before training fence read: {reply:?}").into());
                    }
                    () = barrier.0.notified() => {}
                }
                let pass = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
                if let Some(hold) = write_hold {
                    let start = Arc::clone(&barrier);
                    let writing = pass.run(move |holder, deadline| {
                        Box::pin(async move {
                            let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                            let updated = sqlx::query(
                                "UPDATE game_character_condition_snapshots SET saved_at=clock_timestamp()",
                            )
                            .execute(&mut *tx)
                            .await?;
                            assert_eq!(updated.rows_affected(), 1);
                            start.1.notify_one();
                            tokio::time::sleep(hold).await;
                            tx.rollback().await?;
                            Ok(())
                        })
                    });
                    let (reply, ()) = tokio::try_join!(async { Ok(logout.await) }, writing)?;
                    reply
                } else {
                    barrier.1.notify_one();
                    let first = std::future::poll_fn(|cx| {
                        std::task::Poll::Ready(std::future::Future::poll(logout.as_mut(), cx))
                    })
                    .await;
                    assert!(first.is_pending());
                    pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
                    logout.await
                }
            };

            let (expected_reply, expected_state) = if write_hold.is_some() {
                (LogoutResult::Busy, GameSessionState::Active)
            } else {
                (LogoutResult::Accepted, GameSessionState::Terminal)
            };
            let current = store.current_session(session).await?;
            let state_after_logout = current.session_state();
            if write_hold.is_some() {
                assert_eq!(
                    crate::gameplay_transport::item_fence_of(current),
                    admitted.item_fence
                );
                assert_eq!(
                    owner.logout_command(admitted, 5).await,
                    LogoutReply::Result(LogoutResult::Accepted)
                );
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            assert_eq!(reply, LogoutReply::Result(expected_reply));
            assert_eq!(state_after_logout, expected_state);
            Ok(())
        })
    })
}
