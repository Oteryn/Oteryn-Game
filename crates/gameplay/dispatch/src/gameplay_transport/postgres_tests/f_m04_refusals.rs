use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::autowalk_fixtures::{at, place};
use super::creature_push_fixtures::{bundle, push, reference};
use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::map::boot::{BootPins, boot};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::creature_push::{
    CreaturePushDisposition as Disposition, CreaturePushIntent,
};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use std::sync::Arc;

#[derive(Clone, Copy)]
enum Refusal {
    Diagonal,
    Busy,
    StaleIssuer,
    ControlLost,
    DeadIssuer,
    TravelLocked,
    LaneUnavailable,
    MapUnavailable,
    InvalidFrame,
    NoPvpBoundary,
    Npc,
}

fn check_refusal(name: &'static str, refusal: Refusal) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
                prepare_current_session(&h).await?;
                h.seed_pvp_target().await?;
                observer::admit(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let world_id = super::fixture::fence(1)?.runtime_scope.world_id();
                let deps = Dependencies::with_content_and_capacity(
                    crate::foundation::ChannelContentPin::from_activation(
                        world_id, 1, [1; 32], [2; 32], [3; 32], [4; 32], (0, 0, 7),
                    ),
                    crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
                    crate::spell::cast::v1_spell_book().map_err(debug)?,
                    3,
                )?;
                let (mut bytes, mut pins) = bundle(None)?;
                if matches!(refusal, Refusal::NoPvpBoundary) {
                    use oteryn_world_bundle::writer;
                    let mut fixture = writer::read(&bytes).map_err(debug)?;
                    fixture
                        .sectors
                        .iter_mut()
                        .flat_map(|sector| &mut sector.tiles)
                        .find(|tile| (tile.x, tile.y) == (3, 2))
                        .ok_or("no-PvP origin tile")?
                        .flags = 4;
                    bytes = writer::write(&fixture.manifest, &fixture.sectors, &fixture.spawns)
                        .map_err(debug)?;
                    pins.digest = writer::read(&bytes).map_err(debug)?.digest;
                }
                let map = crate::map::load(&bytes, &pins).map_err(debug)?;
                let world = boot(
                    &bytes,
                    &BootPins {
                        map_revision: crate::map::overlay::map_revision(&map),
                        bundle: pins,
                        start: TilePos {
                            x: 2,
                            y: 2,
                            floor: -7,
                        },
                    },
                    deps.admitted.world_id,
                    deps.admitted.channel_id,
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
                )
                .map_err(debug)?;
                let cells = world
                    .movement_cells(deps.room.movement_cells())
                    .map_err(debug)?;
                let source = matches!(refusal, Refusal::MapUnavailable)
                    .then(crate::gameplay_transport::wire_position::test_scene::source_scene)
                    .transpose()?;
                let mut owner = deps.owner(&h, &authority);
                owner.movement_cells = (&cells).into();
                if let Some(source) = source.as_ref() {
                    assert!(source.capture_room.source_world().is_some());
                    assert!(owner.active_generation.is_none());
                    owner.rooms =
                        crate::gameplay_transport::SeamRooms::new(Some(&source.capture_room), None);
                }

                let mut admitted = deps.admitted;
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(owner.offered_capabilities(), &[6, 13, 82])
                        .ok_or("push capability")?;
                deps.runtime
                    .lock()
                    .await
                    .initialize_pinned_test_position(deps.actor, at(2, 2))
                    .map_err(debug)?;
                let target = observer::initialize(&deps, &owner).await?;
                let mut peer = AdmittedSession {
                    runtime_actor: Some(target),
                    game_session_id: crate::foundation::GameSessionId::decode(&id(110))
                        .map_err(debug)?,
                    ..admitted
                };
                owner.admit_progression_session(&mut peer).await;
                place(&owner, peer, at(3, 2)).await?;
                let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                    h.root.clone(),
                )
                .current_session_at(admitted.game_session_id)
                .await?
                .0;
                owner
                    .runtime
                    .lock()
                    .await
                    .bind_attacker_lease(
                        deps.actor,
                        admitted.game_session_id,
                        current.current_character_lease(),
                    )
                    .map_err(debug)?;
                let travel_witness = if matches!(refusal, Refusal::TravelLocked) {
                    let monster = super::creature_push_fixtures::spawn(
                        &owner, "oteryn:creature.troll", at(3, 3),
                    ).await?;
                    let [anna] = super::classic_quests_fixtures::install(
                        &owner, &admitted, ["oteryn:npc.anna"],
                    ).await?;
                    hold_departure(
                        &owner, deps.actor, crate::gameplay_transport::item_fence_of(current), anna,
                    ).await?;
                    Some(monster)
                } else {
                    None
                };
                let target_ref = reference(&owner, target).await?;
                let owner_ref = &owner;
                let position = |actor| async move {
                    Ok::<_, Box<dyn std::error::Error>>(
                        owner_ref
                            .runtime
                            .lock()
                            .await
                            .borrow_movement_position()
                            .read(actor)
                            .map_err(debug)?
                            .position(),
                    )
                };

                match refusal {
                    Refusal::Diagonal | Refusal::Busy | Refusal::NoPvpBoundary | Refusal::Npc => {
                        let holder = Arc::new(());
                        let mut pushed = target_ref;
                        let mut npc = None;
                        let (destination, expected) = match refusal {
                            Refusal::NoPvpBoundary => (at(4, 2), Disposition::NotPossible),
                            Refusal::Npc => {
                                let [placed] = super::classic_quests_fixtures::install(
                                    &owner,
                                    &admitted,
                                    ["oteryn:npc.mr_morris"],
                                )
                                .await?;
                                let runtime = owner.runtime.lock().await;
                                let actor = runtime
                                    .visible_entities()
                                    .npcs
                                    .into_iter()
                                    .find(|entry| {
                                        entry.actor.placement_identity() == placed.identity
                                    })
                                    .ok_or("visible NPC")?
                                    .actor;
                                assert_eq!(
                                    runtime
                                        .read_movement_actor_position(actor)
                                        .map_err(debug)?
                                        .position(),
                                    at(2, 3)
                                );
                                npc = Some(actor);
                                pushed = placed;
                                (at(3, 3), Disposition::NotEnoughRoom)
                            }
                            Refusal::Diagonal => (at(4, 3), Disposition::NotPossible),
                            Refusal::Busy => {
                                assert!(
                                    owner.begin_actor_step_now(target, &holder).await.is_none()
                                );
                                (at(4, 2), Disposition::NotMovable)
                            }
                            _ => unreachable!(),
                        };
                        let (mut server, mut client) = tokio::io::duplex(1 << 20);
                        let (_, result) = join_two(
                            serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
                            async {
                                loop {
                                    let frame = super::autowalk_fixtures::read(&mut client).await?;
                                    if oteryn_protocol_oteryn::decode_wire_envelope(&frame)?
                                        .message_type()
                                        == oteryn_protocol_oteryn::MessageType::SnapshotCommit
                                    {
                                        break;
                                    }
                                }
                                let result = push(&mut client, 1, pushed, destination).await?;
                                assert_eq!(position(deps.actor).await?, at(2, 2));
                                assert_eq!(position(target).await?, at(3, 2));
                                if let Some(npc) = npc {
                                    assert_eq!(position(npc).await?, at(2, 3));
                                }
                                tokio::io::AsyncWriteExt::shutdown(&mut client).await?;
                                Ok::<_, Box<dyn std::error::Error>>(result)
                            },
                        )
                        .await;
                        assert_eq!(result?, expected as u8);
                    }
                    Refusal::StaleIssuer
                    | Refusal::ControlLost
                    | Refusal::DeadIssuer
                    | Refusal::TravelLocked
                    | Refusal::LaneUnavailable
                    | Refusal::MapUnavailable
                    | Refusal::InvalidFrame => {
                        let mut issuer = admitted.game_session_id;
                        let mut floor = 7;
                        match refusal {
                            Refusal::StaleIssuer => issuer = peer.game_session_id,
                            Refusal::ControlLost => {
                                deps.loss(&h, 60).await?;
                            }
                            Refusal::InvalidFrame => floor = 16,
                            Refusal::DeadIssuer => {
                                deps.initialize(&owner).await;
                                let runtime = owner.runtime.lock().await;
                                let mut states = owner.states.spell_states.lock().await;
                                let hit = states
                                    .apply_creature_damage_native(
                                        &runtime,
                                        deps.actor,
                                        issuer,
                                        u32::MAX,
                                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(owner.owner_now().get()),
                                    )
                                    .ok_or("lethal damage")?;
                                assert!(hit.death.is_some());
                                assert!(states.is_dead(deps.actor));
                            }
                            Refusal::LaneUnavailable | Refusal::MapUnavailable | Refusal::TravelLocked => {}
                            _ => unreachable!(),
                        }
                        let (pushed, y) = if let Some(monster) = travel_witness {
                            (reference(&owner, monster).await?, 3)
                        } else {
                            (target_ref, 2)
                        };
                        let outcome = owner.push_creature_now(
                            deps.actor,
                            issuer,
                            CreaturePushIntent {
                                target: pushed,
                                destination: ActorPosition { x: 4, y, floor },
                            },
                        );
                        let actual = if matches!(refusal, Refusal::LaneUnavailable) {
                            let _lane = owner.spell_lane.try_acquire().ok_or("spell lane")?;
                            let cutoff = tokio::time::Instant::now();
                            tokio::time::timeout(
                                std::time::Duration::from_secs(5),
                                crate::durability::with_holder_deadline(cutoff, outcome),
                            )
                            .await?
                        } else {
                            outcome.await
                        };
                        assert_eq!(actual, Disposition::Rejected);
                        if let Some(monster) = travel_witness {
                            assert_eq!(owner.runtime.lock().await.read_movement_actor_position(monster).map_err(debug)?.position(), at(3, 3));
                        }
                        assert_eq!(position(deps.actor).await?, at(2, 2));
                        assert_eq!(position(target).await?, at(3, 2));
                    }
                }
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
                println!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| format!("{name} panicked"))?
        .map_err(Into::into)
}

async fn hold_departure(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::durability::item_transfer::CurrentCharacterItemFence,
    npc: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    use crate::content::newhaven_travel::NewhavenRoute;
    use crate::durability::character_last_position::LastPositionCell;
    use crate::durability::npc_travel::{PendingArrival, TravelOccurrence};
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::newhaven_travel::{Departure, Invocation};
    use crate::gameplay_transport::npc_travel::{FrozenTravel, TravelCapture, TravelHoldSlot};

    let route = NewhavenRoute::Anna;
    let (x, y, floor) = route.destination();
    let command = CommandRef::new(session.game_session_id, CommandId::new(1).map_err(debug)?);
    let frozen = FrozenTravel {
        command,
        npc: "oteryn:npc.anna".into(),
        route: route.key().into(),
        fare: 0,
        arrival: PendingArrival {
            occurrence: TravelOccurrence::from_bytes(
                crate::gameplay_transport::npc_trade_command::derived(
                    b"oteryn:newhaven-travel:v1",
                    session.game_session_id,
                    1,
                ),
            )
            .map_err(debug)?,
            world_id: owner.world_id,
            destination: LastPositionCell { x, y, floor },
        },
    };
    let mut runtime = owner.runtime.lock().await;
    let position = runtime.read_actor_position(actor).map_err(debug)?;
    let capture = TravelCapture {
        session,
        content: position.context(),
        position_revision: position.revision(),
    };
    let work = runtime.issue_owner_work().map_err(debug)?;
    let mut slot = TravelHoldSlot::default();
    slot.start(
        frozen.clone(),
        capture.clone(),
        work,
        runtime.owner_fence().map_err(debug)?,
        std::time::Instant::now(),
    )
    .map_err(debug)?;
    owner
        .states
        .newhaven_travel
        .holds
        .lock()
        .map_err(debug)?
        .insert(
            session.game_session_id,
            Invocation {
                actor,
                npc,
                capture,
                frozen,
                route: Departure::Tutorial(route),
                refusal: None,
                slot,
                committed: false,
                placed: None,
            },
        );
    assert!(owner.states.newhaven_travel.held(session.game_session_id));
    Ok(())
}

#[test]
fn push_rejects_issuer_with_pending_travel_hold() -> TestResult {
    check_refusal("m04_travel_locked", Refusal::TravelLocked)
}

#[test]
fn player_push_refuses_diagonal_destination() -> TestResult {
    check_refusal("m04_diagonal", Refusal::Diagonal)
}

#[test]
fn player_push_refuses_target_with_step_in_flight() -> TestResult {
    check_refusal("m04_busy_step", Refusal::Busy)
}

#[test]
fn player_push_rejects_issuer_bound_to_another_session() -> TestResult {
    check_refusal("m04_stale_issuer", Refusal::StaleIssuer)
}

#[test]
fn player_push_rejects_issuer_after_control_loss() -> TestResult {
    check_refusal("m04_control_lost", Refusal::ControlLost)
}

#[test]
fn player_push_rejects_destination_outside_wire_frame() -> TestResult {
    check_refusal("m04_invalid_frame", Refusal::InvalidFrame)
}

// Crystal 201189f8 src/game/game.cpp:1708-1710 forbids pushing out of a no-PvP tile.
#[test]
fn player_push_cannot_leave_no_pvp_zone() -> TestResult {
    check_refusal("m04_no_pvp_boundary", Refusal::NoPvpBoundary)
}

// Canary game.cpp:1878 returns NOT_ENOUGH_ROOM for an NPC even with a clear landing.
#[test]
fn push_refuses_npc_with_free_destination() -> TestResult {
    check_refusal("m04_npc", Refusal::Npc)
}

#[test]
fn player_push_rejects_dead_issuer() -> TestResult {
    check_refusal("m04_dead_issuer", Refusal::DeadIssuer)
}

#[test]
fn player_push_rejects_when_spell_lane_misses_holder_deadline() -> TestResult {
    check_refusal("m04_lane_unavailable", Refusal::LaneUnavailable)
}

#[test]
fn player_push_rejects_source_map_without_active_content() -> TestResult {
    check_refusal("m04_map_unavailable", Refusal::MapUnavailable)
}
