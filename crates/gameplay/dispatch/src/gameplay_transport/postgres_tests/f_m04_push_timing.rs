use super::autowalk_fixtures::{at, place};
use super::creature_push_fixtures::{
    TIMER_TICK, bundle, prepare, push, push_after_delay, reference, spawn,
};
use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::fixture::{Harness, debug, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::creature_push::{PUSH_DELAY, PUSH_DELAY_STARTED};
use crate::map::boot::{BootPins, boot};
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::creature_push::CreaturePushDisposition as Disposition;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

#[derive(Clone, Copy)]
enum Case {
    ExhaustionBoundary,
    LostReply,
    ReservedTrap,
}

fn creature_trap_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let scope = super::fixture::fence(1)?.runtime_scope;
                let world_id = scope.world_id();
                let channel =
                    crate::foundation::ChannelId::decode(&super::fixture::id(43)).map_err(debug)?;
                let (controller, native_pin) =
                    production_generation_with_pin(world_id, "content-1")?;
                let active = controller.active().ok_or("active generation")?;
                let entry = native_pin.qualified_room();
                let trap = TilePos {
                    x: 4,
                    y: 2,
                    floor: -7,
                };
                let (bytes, bundle) = bundle(Some(3944))?;
                let base = crate::map::load(&bytes, &bundle).map_err(debug)?;
                let world = boot(
                    &bytes,
                    &BootPins {
                        map_revision: crate::map::overlay::map_revision(&base),
                        bundle,
                        start: TilePos {
                            x: 2,
                            y: 2,
                            floor: -7,
                        },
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
                )
                .map_err(debug)?;
                let cells = world
                    .movement_cells(entry.movement_cells())
                    .map_err(debug)?;
                let room = entry
                    .bundle_view(
                        cells.clone(),
                        native_pin.frame_binding().digest(),
                        world.map_revision_digest(),
                        crate::content::NativeEntryStart {
                            x: 2,
                            y: 2,
                            floor: 7,
                        },
                    )
                    .ok_or("trap room")?;
                let pin = ChannelContentPin::from_activation(
                    world_id,
                    native_pin.activation_sequence(),
                    native_pin.identity().server_artifact_digest(),
                    native_pin.identity().client_artifact_digest(),
                    room.frame_binding().digest(),
                    room.map_revision_digest(),
                    (2, 2, 7),
                );
                let mut deps = Dependencies::with_content(
                    pin,
                    entry.clone(),
                    active
                        .native_gameplay()
                        .ok_or("native content")?
                        .spell_book()
                        .clone(),
                )?;
                deps.combat_room = Some(room);
                let mut owner = deps.owner(&h, &authority);
                owner.active_generation = Some(active);
                owner.movement_cells = (&cells).into();
                deps.runtime
                    .lock()
                    .await
                    .initialize_first_entry_position(deps.actor)
                    .map_err(debug)?;
                let mut admitted = deps.admitted;
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 13, 82])
                        .ok_or("push capability")?;
                let (mut server, mut client) = tokio::io::duplex(1 << 20);
                let (_, result) = PUSH_DELAY_STARTED
                    .scope(
                        Default::default(),
                        join_two(
                            serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
                            async {
                                prepare(&mut client, &owner).await?;
                                place(&owner, admitted, at(3, 3)).await?;
                                let troll =
                                    spawn(&owner, "oteryn:creature.troll", at(3, 2)).await?;
                                let target = reference(&owner, troll).await?;
                                let map = owner.bundle_map().ok_or("trap map")?;
                                let appearance = || -> TestResult<u16> {
                                    Ok(map
                                        .facts
                                        .base_entry(trap, 1, 3)
                                        .ok_or("trap tile")?
                                        .appearance_id)
                                };
                                let health = || async {
                                    deps.runtime
                                        .lock()
                                        .await
                                        .live_creature_health(troll)
                                        .ok_or("troll health")
                                };
                                let position = || async {
                                    deps.runtime
                                        .lock()
                                        .await
                                        .read_movement_actor_position(troll)
                                        .map_err(debug)
                                };
                                let baseline_hp = health().await?;
                                assert_eq!(appearance()?, 3944);

                                // Inhibit Tokio's automatic time advances during real SQL I/O.
                                let (release, freeze) = std::sync::mpsc::channel::<()>();
                                let freeze = tokio::task::spawn_blocking(move || {
                                    let _ = freeze.recv_timeout(Duration::from_secs(30));
                                });
                                tokio::time::pause();
                                let assertions = async {
                                    if matches!(case, Case::ReservedTrap) {
                                        let key = crate::map::view::placement_key(trap, 1)
                                            .ok_or("trap placement")?;
                                        let before = map.facts.object_revision(key);
                                        let closed = map
                                            .facts
                                            .quest_callback_replacement(key, 3945)
                                            .ok_or("closed trap definition")?;
                                        let reservation = map
                                            .facts
                                            .reserve_source_boss_lever(key, before, closed)
                                            .ok_or("trap placement revision reservation")?;
                                        assert_eq!(
                                            push_after_delay(&mut client, 1, target, at(4, 2))
                                                .await?,
                                            Disposition::Moved as u8,
                                        );
                                        assert_eq!(position().await?.position(), at(4, 2));
                                        assert_eq!(map.facts.object_revision(key), before);
                                        assert_eq!(appearance()?, 3944);
                                        assert_eq!(health().await?, baseline_hp);
                                        drop(reservation);
                                        return Ok(());
                                    }
                                    let before = tokio::time::Instant::now();
                                    let reply =
                                        push_after_delay(&mut client, 1, target, at(4, 2)).await?;
                                    assert_eq!(
                                        tokio::time::Instant::now(),
                                        before + PUSH_DELAY + TIMER_TICK
                                    );
                                    let landed = position().await?;
                                    assert_eq!(landed.position(), at(4, 2));
                                    // Crystal 201189f8 data/scripts/movements/trap.lua:5,35-44.
                                    assert_eq!(appearance()?, 3945);
                                    let after_hp = health().await?;
                                    assert!(
                                        (15..=30).any(|raw| baseline_hp - after_hp
                                            == ((raw - 1) * 11 + 5) / 10)
                                    );

                                    match case {
                                        Case::ExhaustionBoundary => {
                                            assert_eq!(reply, Disposition::Moved as u8);
                                            tokio::time::advance(Duration::from_millis(999)).await;
                                            assert_eq!(
                                                push(&mut client, 2, target, at(4, 3)).await?,
                                                Disposition::Exhausted as u8
                                            );
                                            assert_eq!(position().await?, landed);
                                            assert_eq!(appearance()?, 3945);
                                            assert_eq!(health().await?, after_hp);
                                            tokio::time::advance(Duration::from_millis(1)).await;
                                            assert_eq!(
                                                push_after_delay(&mut client, 3, target, at(4, 3))
                                                    .await?,
                                                Disposition::Moved as u8
                                            );
                                            assert_eq!(position().await?.position(), at(4, 3));
                                            // Crystal 201189f8 data/scripts/movements/trap.lua:59-69.
                                            assert_eq!(appearance()?, 3944);
                                        }
                                        Case::LostReply => {
                                            // Discard the first reply at the transport boundary and
                                            // retransmit the original command ID and exact payload.
                                            assert_eq!(
                                                push(&mut client, 1, target, at(4, 2)).await?,
                                                Disposition::Moved as u8
                                            );
                                            assert_eq!(position().await?, landed);
                                            assert_eq!(appearance()?, 3945);
                                        }
                                        Case::ReservedTrap => unreachable!(),
                                    }
                                    assert_eq!(health().await?, after_hp);
                                    Ok::<(), Box<dyn std::error::Error>>(())
                                }
                                .await;
                                tokio::time::resume();
                                drop(release);
                                freeze.await?;
                                client.shutdown().await?;
                                assertions
                            },
                        ),
                    )
                    .await;
                result?;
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

// Crystal 201189f8 src/config/configmanager.cpp:390 sets a 1000 ms push delay.
// The Oteryn contract applies this interval between committed pushes.
#[test]
fn push_exhaustion_expires_at_exactly_one_second_and_trap_reopens_on_exit() -> TestResult {
    creature_trap_case("m04_exact_exhaustion", Case::ExhaustionBoundary)
}

#[test]
fn lost_trap_push_reply_replays_without_relocation_or_second_hit() -> TestResult {
    creature_trap_case("m04_lost_trap_reply", Case::LostReply)
}

// Crystal 201189f8 data/scripts/movements/trap.lua:35-44 transforms the trap
// before invoking combat. Reserve the map placement so the close cannot commit.
#[test]
fn pushed_monster_takes_no_trap_damage_when_trap_cannot_close() -> TestResult {
    creature_trap_case("m04_trap_transform_before_hit", Case::ReservedTrap)
}
