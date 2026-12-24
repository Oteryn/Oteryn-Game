use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::autowalk_fixtures::{at, place};
use super::creature_push_fixtures::{bundle, reference};
use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::f_m04_push_clock::prepare_push_policy;
use super::fixture::{Harness, debug, fence, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{AuthenticatedTransportRefV1, ChannelContentPin, ChannelId, GameSessionId};
use crate::gameplay_transport::connection::{
    AdmittedSession, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, ResumeAttempt,
};
use crate::gameplay_transport::paced_movement::special_movement::SPECIAL_MOVEMENT_POLICY_CHECKOUT;
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use crate::map::boot::{BootPins, boot};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::creature_push::{CreaturePushDisposition, CreaturePushIntent};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

#[derive(Clone, Copy)]
enum Case {
    PusherReplaced,
    TargetReplaced,
    StepClock,
    Diagonal,
}

fn player_push_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
                let recovery = match case {
                    Case::StepClock | Case::Diagonal => {
                        prepare_current_session(&h).await?;
                        None
                    }
                    Case::PusherReplaced | Case::TargetReplaced => {
                        let recovery = RecoverySource::start(&h).await?;
                        prepare_owned_session(&h).await?;
                        Some(recovery)
                    }
                };
                h.seed_pvp_target().await?;
                observer::admit(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let scope = fence(1)?.runtime_scope;
                let world_id = scope.world_id();
                let channel = ChannelId::decode(&id(43)).map_err(debug)?;
                let (controller, pin) = production_generation_with_pin(world_id, "content-1")?;
                let active = controller.active().ok_or("active generation")?;
                let entry = pin.qualified_room();
                let (bytes, bundle) = bundle(None)?;
                let base = crate::map::load(&bytes, &bundle).map_err(debug)?;
                let world = boot(
                    &bytes,
                    &BootPins {
                        map_revision: crate::map::overlay::map_revision(&base),
                        bundle,
                        start: TilePos { x: 2, y: 2, floor: -7 },
                    },
                    world_id,
                    channel,
                    |key| {
                        Some(crate::map::facts::ItemDefinition {
                            reference: std::num::NonZeroU32::new(match key {
                                "oteryn:item.tibia.i3944" => 4,
                                "oteryn:item.tibia.i3945" => 5,
                                "oteryn:item.tibia.i12368" => 6,
                                "oteryn:item.tibia.i12369" => 7,
                                _ => return None,
                            })?,
                            solid: Some(false),
                            blocks_projectile: false,
                            pickupable: false,
                            door: false,
                        })
                    },
                ).map_err(debug)?;
                let cells = world.movement_cells(entry.movement_cells()).map_err(debug)?;
                let room = entry.bundle_view(
                    cells.clone(),
                    pin.frame_binding().digest(),
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart { x: 2, y: 2, floor: 7 },
                ).ok_or("push room")?;
                let runtime_pin = ChannelContentPin::from_activation(
                    world_id,
                    pin.activation_sequence(),
                    pin.identity().server_artifact_digest(),
                    pin.identity().client_artifact_digest(),
                    room.frame_binding().digest(),
                    room.map_revision_digest(),
                    (2, 2, 7),
                );
                prepare_push_policy(&h, scope, &room).await?;
                let mut deps = Dependencies::with_content(
                    runtime_pin,
                    entry.clone(),
                    active.native_gameplay().ok_or("native gameplay")?.spell_book().clone(),
                )?;
                deps.combat_room = Some(room);
                let mut owner = deps.owner(&h, &authority);
                if let Some(recovery) = &recovery {
                    owner.evidence = &recovery.evidence;
                }
                owner.active_generation = Some(active);
                owner.movement_cells = (&cells).into();
                let store = FreshAdmissionStore::from_root(h.root.clone());
                let mut primary = deps.admitted;
                primary.first_entry = FirstEntryOutcome::Positioned;
                let current = store.current_session(primary.game_session_id).await?;
                primary.item_fence = item_fence_of(current);
                owner.states.command_ingress.admit(primary.game_session_id);
                {
                    let mut runtime = owner.runtime.lock().await;
                    runtime.initialize_first_entry_position(deps.actor).map_err(debug)?;
                    runtime.bind_attacker_lease(
                        deps.actor, primary.game_session_id, current.current_character_lease(),
                    ).map_err(debug)?;
                }
                deps.initialize(&owner).await;
                owner.admit_progression_session(&mut primary).await;
                let peer_actor = observer::initialize(&deps, &owner).await?;
                let mut peer = AdmittedSession {
                    runtime_actor: Some(peer_actor),
                    game_session_id: GameSessionId::decode(&id(110)).map_err(debug)?,
                    controller: None,
                    ..primary
                };
                peer.item_fence = item_fence_of(store.current_session(peer.game_session_id).await?);
                owner.admit_progression_session(&mut peer).await;
                place(&owner, peer, at(3, 2)).await?;

                let (pusher, pushed, destination) = match case {
                    Case::PusherReplaced | Case::StepClock => (primary, peer, at(4, 2)),
                    Case::Diagonal => (primary, peer, at(4, 3)),
                    Case::TargetReplaced => (peer, primary, at(1, 2)),
                };
                let pusher_actor = pusher.runtime_actor.ok_or("pusher actor")?;
                let target_actor = pushed.runtime_actor.ok_or("pushed actor")?;
                let intent = CreaturePushIntent {
                    target: reference(&owner, target_actor).await?,
                    destination: ActorPosition { x: destination.x, y: destination.y, floor: destination.floor },
                };
                let push = owner.push_creature_now(pusher_actor, pusher.game_session_id, intent);
                // The direct owner call has no wire command to supply its
                // deadline. Give the two PostgreSQL controller transitions a
                // bounded foreground window like the reconnect fixture does.
                let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
                crate::durability::with_holder_deadline(deadline, async {
                match case {
                    Case::StepClock => {
                        assert_eq!(owner.actor_step_deadline_now(target_actor).await, None);
                        assert_eq!(push.await, CreaturePushDisposition::Moved);
                        let holder = Arc::new(());
                        let due = owner.actor_step_deadline_now(target_actor).await
                            .ok_or("a successful push must restart the target step clock")?;
                        assert_eq!(owner.begin_actor_step_now(target_actor, &holder).await, Some(due));

                        tokio::time::pause();
                        tokio::time::advance(due.saturating_duration_since(tokio::time::Instant::now())).await;
                        assert_eq!(owner.begin_actor_step_now(target_actor, &holder).await, None);
                        tokio::time::resume();
                    }
                    Case::Diagonal => {
                        assert_eq!(push.await, CreaturePushDisposition::Moved);
                        assert_eq!(
                            owner.runtime.lock().await.read_actor_position(target_actor).map_err(debug)?.position(),
                            destination,
                        );
                    }
                    Case::PusherReplaced | Case::TargetReplaced => {
                        let origin = owner.runtime.lock().await.read_actor_position(target_actor).map_err(debug)?;
                        let barrier = Arc::new((Notify::new(), Notify::new()));
                        // This hook runs after STEP captured its transport
                        // generation and released its runtime and lane guards.
                        let mut in_flight = std::pin::pin!(
                            SPECIAL_MOVEMENT_POLICY_CHECKOUT.scope(Arc::clone(&barrier), push)
                        );
                        tokio::time::timeout(Duration::from_secs(20), async {
                            tokio::select! {
                                () = barrier.0.notified() => {}
                                outcome = &mut in_flight =>
                                    return Err(format!("push ended before the STEP wait: {outcome:?}").into()),
                            }
                            assert!(owner.runtime.lock().await.forced_player_step_current(
                                target_actor, pushed.game_session_id,
                            ));
                            replace_controller(&owner, primary).await
                        }).await??;
                        barrier.1.notify_one();
                        assert_eq!(in_flight.await, CreaturePushDisposition::NotPossible);
                        assert_eq!(
                            owner.runtime.lock().await.read_actor_position(target_actor).map_err(debug)?,
                            origin,
                        );
                        assert!(owner.drain_step_publication(target_actor, pushed.game_session_id).await.map_err(debug)?.is_none());
                    }
                }
                    Ok::<(), Box<dyn std::error::Error>>(())
                }).await?;

                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
                println!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            }).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| format!("{name} panicked"))?
        .map_err(Into::into)
}

async fn replace_controller(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    old: AdmittedSession,
) -> TestResult {
    assert_eq!(
        owner.lose_control(old, Duration::ZERO, None).await,
        ControlLossResult::Recorded,
    );
    let token = RecoverySource::token(2)?;
    let replacement = owner
        .resume(ResumeAttempt {
            game_session_id: old.game_session_id,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
            last_applied_server_sequence: old.continuity.server_sequence,
            supported_capabilities: &[],
        })
        .await
        .map_err(debug)?;
    assert_eq!(replacement.runtime_actor, old.runtime_actor);
    assert_eq!(
        replacement.continuity.connection_generation,
        old.continuity.connection_generation + 1,
    );
    assert!(!owner.command_controller_current(old).await);
    assert!(owner.command_controller_current(replacement).await);
    Ok(())
}

// Crystal 201189f8 src/creatures/creature.cpp:444-446 restarts the moved
// creature's step clock, including a move that another player caused.
#[test]
fn successful_push_restarts_target_step_clock_until_its_deadline() -> TestResult {
    player_push_case("m04_target_clock", Case::StepClock)
}

#[test]
fn pusher_reconnect_during_target_step_revokes_old_push() -> TestResult {
    player_push_case("m04_pusher_replaced", Case::PusherReplaced)
}

#[test]
fn target_reconnect_during_forced_step_revokes_old_publication() -> TestResult {
    player_push_case("m04_target_replaced", Case::TargetReplaced)
}

// Crystal 201189f8 src/game/game.cpp:1667-1770: a player is pushed diagonally like any creature.
#[test]
fn player_push_moves_diagonally() -> TestResult {
    player_push_case("m04_diagonal", Case::Diagonal)
}
