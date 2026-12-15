//! Drive the retained Doomforge teleport through the session's normal paced STEP.
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{channel_content_pin::ChannelContentPin, qualify_native_entry_room};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::boot::{boot, tests as fixture};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use oteryn_world_bundle::{bundle, sector, writer};

const START: TilePos = TilePos {
    x: 34040,
    y: 32330,
    floor: -14,
};
const LEVER: TilePos = TilePos { x: 34058, y: 32394, floor: -14 };
const ARENA_EXIT: TilePos = TilePos { x: 34058, y: 32403, floor: -14 };
const STAGING: TilePos = TilePos { y: LEVER.y + 1, ..LEVER };
const ARENA_ENTRY: MovementLocalPosition = MovementLocalPosition { x: 34034, y: 32340, floor: 14 };
const WICKED_TRACK: &str =
    "oteryn:quest-progress/crystalserver/quest/u14_10/no_rest_for_the_wicked";

const PORTAL: TilePos = TilePos { x: 34041, ..START };
const FORGE: TilePos = TilePos {
    x: 34062,
    y: 32334,
    ..START
};

#[test]
fn nrwicked_doomforge_step_cannot_use_a_retargeted_destination() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(
        admin,
        "nrwicked_doomforge_retargeted",
        TilePos {
            y: FORGE.y + 1,
            ..FORGE
        },
    )
}

#[test]
fn nrwicked_doomforge_step_cannot_use_the_raw_destination() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, "nrwicked_doomforge", FORGE)
}

#[test]
fn nrwicked_two_admitted_players_can_leave_after_the_hard_win() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_party", FORGE, Scenario::HardWin)
}

#[test]
fn nrwicked_abandoned_attempt_releases_actors_but_retains_admission_cooldown() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_abandonment", FORGE, Scenario::Abandonment)
}

#[test]
fn nrwicked_lost_admission_commit_ack_replays_and_publishes() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_admission_ack", FORGE, Scenario::AdmissionAckLost)
}

#[test]
fn nrwicked_paid_lever_defers_lethal_periodic_damage() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_paid_periodic", FORGE, Scenario::PaidPeriodic)
}

#[test]
fn nrwicked_paid_lever_reserves_an_empty_staging_pad() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_reserved_pad", FORGE, Scenario::ReservedPad)
}

#[test]
fn nrwicked_reserved_start_allows_a_valid_saved_login() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_reserved_start", FORGE, Scenario::ReservedStart)
}

#[test]
fn nrwicked_reconnect_grace_retains_the_fight_until_expiry() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_reconnect", FORGE, Scenario::ReconnectGrace)
}

#[test]
fn nrwicked_fire_deadline_is_measured_from_shield_raise() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(
        admin,
        "nrwicked_fire_deadline",
        FORGE,
        Scenario::FireDeadline,
    )
}

#[test]
fn nrwicked_successor_keeps_paid_cooldown_before_publication() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_paid_before_publish", FORGE, Scenario::PaidBeforePublication)
}

#[test]
fn nrwicked_successor_keeps_paid_cooldown_after_publication() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_paid_after_publish", FORGE, Scenario::PaidAfterPublication)
}

#[test]
fn nrwicked_charge_refuses_stale_party_session_without_payment() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_stale_charge", FORGE, Scenario::StaleCharge)
}

#[test]
fn nrwicked_paid_projection_recovers_once_from_peer_input() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    run_case(admin, "nrwicked_paid_resume", FORGE, Scenario::ResumePublication)
}

#[test]
fn nrwicked_paid_wire_use_recovers_with_spare_pad_occupied() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    run_case(admin, "nrwicked_paid_wire", FORGE, Scenario::WireRecovery)
}

#[test]
fn nrwicked_bag_retry_releases_the_channel_and_reproves_control() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_bag_retry", FORGE, Scenario::BagRetry)
}

#[test]
fn nrwicked_carried_container_move_ignores_an_unrelated_drop() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_carried_epoch", FORGE, Scenario::CarriedGroundEpoch)
}

#[test]
fn nrwicked_ground_to_backpack_retries_an_unavailable_projection() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_pickup_projection", FORGE, Scenario::PickupProjectionRetry)
}

#[test]
fn nrwicked_charge_reproves_live_party_control_before_payment() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case(admin, "nrwicked_stale_live_party", FORGE, Scenario::StaleLiveCharge)
}

#[derive(Clone, Copy)]
enum Scenario {
    Portal,
    HardWin,
    Abandonment,
    ReconnectGrace,
    FireDeadline,
    AdmissionAckLost,
    ReservedPad,
    PaidPeriodic,
    ReservedStart,
    PaidBeforePublication,
    ResumePublication,
    WireRecovery,
    PaidAfterPublication,
    StaleCharge,
    BagRetry,
    CarriedGroundEpoch,
    PickupProjectionRetry,
    StaleLiveCharge,
}

fn run(admin: String, fixture_name: &'static str, destination: TilePos) -> TestResult {
    run_case(admin, fixture_name, destination, Scenario::Portal)
}

async fn container_moves_across_ground_changes(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    dropper: crate::foundation::ExactActorRef,
    dropper_fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    case: Scenario,
) -> TestResult {
    use crate::durability::item_transfer::CurrentCharacterItemFence;
    use crate::gameplay_transport::{
        connection::UseCommand,
        item_move::{LoopMove, LoopMoveResult, LoopTarget},
        item_view::ItemKey,
        loop_move::{FAIL_GROUND_MOVE_READ_ONCE, GROUND_MOVE_READ},
    };
    use oteryn_protocol_oteryn::item_view::WorldTilePosition;
    use super::{
        boss_activity_fixtures::{SqlContention, seed_contention_move},
        fixture::id,
        item_look_fixtures::seed_character_backpack_id,
    };
    seed_contention_move(h).await?;
    seed_character_backpack_id(
        h,
        *dropper_fence.character_id.as_bytes(),
        80,
        &[("oteryn:item.tibia.i3031", 1)],
    ).await?;
    let moving = |actor, fence: CurrentCharacterItemFence, command_id, item, target| {
        owner.move_loop_item_with_house_capacity(
            actor,
            UseCommand {
                game_session_id: fence.game_session_id,
                command_id,
                item_fence: Some(fence),
            },
            LoopMove { item: ItemKey::Instance(id(item)), count: None, target, slot: None },
            false,
        )
    };
    let drop_item = || moving(dropper, dropper_fence, 91, 81, LoopTarget::Ground(WorldTilePosition {
        x: i32::from(STAGING.x), y: i32::from(STAGING.y), floor: STAGING.floor.into(),
    }));
    if matches!(case, Scenario::PickupProjectionRetry) {
        assert_eq!(drop_item().await, LoopMoveResult::Committed);
        let pickup = moving(actor, fence, 92, 81, LoopTarget::MainBackpack);
        assert_eq!(
            FAIL_GROUND_MOVE_READ_ONCE.scope(std::cell::Cell::new(true), pickup).await,
            LoopMoveResult::Committed,
            "a temporarily unavailable Ground projection must retry before classifying a pickup",
        );
        return Ok(());
    }
    let barrier = std::sync::Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
    let contention = SqlContention::new("item_loop_move");
    let carried = contention.observe(GROUND_MOVE_READ.scope(
        (barrier.clone(), Default::default()),
        moving(actor, fence, 90, 72, LoopTarget::Container(ItemKey::Instance(id(71)))),
    ));
    tokio::pin!(carried);
    tokio::select! {
        result = &mut carried => return Err(format!("carried move ended before Ground read: {result:?}").into()),
        () = barrier.0.notified() => {}
    }
    let epoch = owner.states.loop_ground.epoch();
    assert_eq!(drop_item().await, LoopMoveResult::Committed);
    assert_ne!(owner.states.loop_ground.epoch(), epoch);
    barrier.1.notify_one();
    tokio::select! {
        result = &mut carried => assert_eq!(result, LoopMoveResult::Committed),
        () = contention.retry() => return Err("an unrelated drop forced the carried move to retry".into()),
    }
    Ok(())
}

fn run_case(
    admin: String,
    fixture_name: &'static str,
    destination: TilePos,
    case: Scenario,
) -> TestResult {
    let started = std::time::Instant::now();
    let stack_bytes = if matches!(case, Scenario::AdmissionAckLost) {
        scenario_thread::LARGE_STACK_BYTES
    } else {
        scenario_thread::DEFAULT_STACK_BYTES
    };
    let result = std::thread::Builder::new()
        .stack_size(stack_bytes)
        .spawn(move || {
            scenario(admin, fixture_name, destination, case).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Doomforge scenario thread panicked")?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {fixture_name} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result.map_err(Into::into)
}

fn scenario(
    admin: String,
    fixture_name: &'static str,
    destination: TilePos,
    case: Scenario,
) -> TestResult {
    let encounter = !matches!(case, Scenario::Portal);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let h = runtime.block_on(Harness::create_with_admission_seed(admin, fixture_name, true, false))?;
    runtime
        .block_on(h.run_case(async |h| {
            prepare_current_session(h).await?;
            if encounter {
                h.seed_appearance_observer().await?;
                super::appearance_change_postgres_fixtures::observer_visibility_tests::admit(h).await?;
            }
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let initial = Dependencies::new()?;
            let world = initial.admitted.world_id;
            let channel = initial.admitted.channel_id;
            let production = if encounter {
                Some(super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?)
            } else {
                None
            };
            let generation = production.as_ref().and_then(|(controller, _)| controller.active());
            let native = generation.and_then(|g| g.native_gameplay());
            let room = if let Some((_, pin)) = &production {
                pin.qualified_room().clone()
            } else {
                qualify_native_entry_room(world).map_err(debug)?
            };
            let (bytes, pins) = portal_fixture(destination, native)?;
            let map = boot(&bytes, &pins, world, channel, |key| {
                if let Some(native) = native {
                    return crate::map::boot::native_item_definition(Some(native), key);
                }
                (key == "oteryn:item.tibia.i37000")
                    .then(|| fixture::floor_items("oteryn:item.tibia.i37001"))
                    .flatten()
            }).map_err(debug)?;
            assert_eq!(map.floors().teleport(PORTAL), Some(destination));
            let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
            let spawn = match case {
                Scenario::ReservedPad => ARENA_EXIT,
                Scenario::Portal => START,
                _ => STAGING,
            };
            let pin = ChannelContentPin::from_activation(
                world,
                1,
                room.compiled().server_digest(),
                room.compiled().client_digest(),
                map.frame_binding_digest(world),
                map.map_revision_digest(),
                (i32::from(spawn.x), i32::from(spawn.y), 14),
            );
            let mut deps = Dependencies::with_content_and_capacity(
                pin.clone(),
                room.clone(),
                crate::spell::SpellBook::new(vec![]).map_err(debug)?,
                if encounter { 16 } else { 2 },
            )?;
            if matches!(case, Scenario::FireDeadline | Scenario::ReconnectGrace | Scenario::WireRecovery | Scenario::PaidPeriodic) {
                deps.combat_room = Some(room.bundle_view(
                    cells.clone(),
                    pin.frame_binding_digest(),
                    pin.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: i32::from(spawn.x),
                        y: i32::from(spawn.y),
                        floor: 14,
                    },
                ).ok_or("qualified Doomforge AI bundle room")?);
            }
            let recovery_source = if matches!(case, Scenario::ReconnectGrace | Scenario::WireRecovery) {
                Some(super::house_transfer_fixtures::RecoverySource::start(h).await?)
            } else {
                None
            };
            let mut owner = deps.owner(h, &authority);
            if let Some(source) = &recovery_source {
                owner.evidence = &source.evidence;
            }
            owner.movement_cells = (&cells).into();
            owner.active_generation = generation;
            let session = deps.admitted.game_session_id;
            {
                let mut runtime = deps.runtime.lock().await;
                if matches!(case, Scenario::ReservedPad) {
                    runtime.initialize_pinned_test_position(deps.actor, MovementLocalPosition {
                        x: i32::from(STAGING.x), y: i32::from(STAGING.y), floor: 14,
                    }).map_err(debug)?;
                } else {
                    runtime.initialize_first_entry_position(deps.actor).map_err(debug)?;
                }
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .initialize(
                        &runtime,
                        deps.actor,
                        session,
                        crate::gameplay_transport::actor_spell::tests::FACTS,
                        (0, 0),
                        owner.owner_now(),
                    )
                    .ok_or("spell state")?;
            }
            if encounter {
                owner.quest_catalogue = Some(std::sync::Arc::new(
                    oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                        .map_err(debug)?
                        .catalogue()
                        .clone(),
                ));
                let lever_key = bundle::placement_key(LEVER.floor, LEVER.x, LEVER.y, 2)
                    .ok_or("lever placement")?;
                let mut lever_placement = map.base().digest().to_vec();
                lever_placement.extend_from_slice(&lever_key.to_be_bytes());
                sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                    .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
                sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
                    .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice())
                    .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice())
                    .bind(pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
                if matches!(case, Scenario::Abandonment) {
                    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) SELECT encode($1,'hex')::uuid,epoch,$2,'doomforge-fixture',$2,$3,$4,'TIBIA_SERVER_SAVE_BERLIN_06',1,statement_timestamp(),to_char((statement_timestamp() AT TIME ZONE 'Europe/Berlin')-interval '6 hours','YYYY-MM') FROM generate_series(0,2) AS epoch")
                        .bind(world.as_bytes().as_slice()).bind(pin.server_artifact_digest().as_slice())
                        .bind(pin.client_artifact_digest().as_slice()).bind(pin.frame_binding_digest().as_slice())
                        .execute(&h.pool).await?;
                    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,2)")
                        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
                    sqlx::query("INSERT INTO game_world_daily_boosts(world_id,reset_epoch,creature_key,boss_key) VALUES(encode($1,'hex')::uuid,1,'fixture:creature','oteryn:creature.arbaziloth'),(encode($1,'hex')::uuid,2,'fixture:creature','oteryn:creature.outburst')")
                        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
                    owner.reset_epoch = 2;
                }
                two_player_encounter(
                    h, &deps, &mut owner, deps.admitted, lever_placement, map.facts(), case,
                )
                    .await?;
                return Ok(());
            }
            deps.bind_current_lease(&owner).await?;
            let (outcome, _) = owner
                .paced_step(deps.actor, session, StepDirection::East)
                .await;
            assert_eq!(outcome.disposition, StepDisposition::Blocked);
            assert_eq!(
                deps.runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position(),
                MovementLocalPosition {
                    x: i32::from(START.x),
                    y: i32::from(START.y),
                    floor: 14
                },
            );
            assert!(crate::map::floor::is_teleport(
                &cells,
                crate::content::LogicalCell {
                    x: i32::from(PORTAL.x),
                    y: i32::from(PORTAL.y),
                    z: -i32::from(PORTAL.floor),
                },
            ));
            Ok(())
        }))
}

fn portal_fixture(
    destination: TilePos,
    native: Option<&crate::content::native_gameplay::NativeGameplayState>,
) -> TestResult<(Vec<u8>, crate::map::boot::BootPins)> {
    let (bytes, mut pins) = fixture::teleport_bundle();
    let mut manifest = bundle::read(&bytes)?.manifest;
    manifest.world = bundle::Extent {
        min_x: if native.is_some() { 34025 } else { START.x - 3 },
        min_y: if native.is_some() { 32322 } else { START.y },
        max_x: if native.is_some() { destination.x.max(STAGING.x) + 1 } else { destination.x + 1 },
        max_y: if native.is_some() { ARENA_EXIT.y + 1 } else { destination.y + 1 },
        floors: vec![START.floor],
    };
    let mut portal = manifest.palette.pop().ok_or("portal palette")?;
    portal.key = "oteryn:item.tibia.i37000".into();
    manifest.palette.truncate(1);
    if let Some(native) = native {
        portal.id = crate::map::boot::native_item_definition(Some(native), &portal.key)
            .ok_or("production portal")?.reference.get() - 1;
    }
    manifest.palette.push(portal);
    if let Some(native) = native {
        for key in ["oteryn:item.tibia.i2342", "oteryn:item.tibia.i8911"] {
            let definition = crate::map::boot::native_item_definition(Some(native), key)
                .ok_or("production lever stack item")?;
            manifest.palette.push(bundle::PaletteEntry {
                key: key.into(), family: bundle::Family::Item, id: definition.reference.get() - 1, terrain: None,
            });
        }
    }
    let tile = |at: TilePos| sector::Tile {
        x: at.x,
        y: at.y,
        flags: 0,
        house: 0,
        zones: vec![],
        items: vec![sector::Item {
            palette: 0,
            depth: 0,
            attrs: sector::Attrs::default(),
        }],
    };
    let mut entrance = tile(PORTAL);
    entrance.items.push(sector::Item {
        palette: 1,
        depth: 0,
        attrs: sector::Attrs {
            teleport: Some((
                destination.x,
                destination.y,
                destination.floor.to_ne_bytes()[0],
            )),
            ..Default::default()
        },
    });
    let mut tiles = std::collections::BTreeMap::<_, Vec<_>>::new();
    let mut add = |tile: sector::Tile| {
        tiles.entry((tile.x / 32, tile.y / 32)).or_default().push(tile);
    };
    if native.is_some() {
        for y in 32322..=32341 {
            for x in 34025..=34043 {
                if (x, y) != (PORTAL.x, PORTAL.y) {
                    add(tile(TilePos { x, y, ..START }));
                }
            }
        }
        for y in STAGING.y..=STAGING.y + 4 {
            add(tile(TilePos { y, ..STAGING }));
        }
        add(tile(TilePos { x: STAGING.x + 1, y: STAGING.y + 1, ..STAGING }));
        add(tile(ARENA_EXIT));
        let mut lever = tile(LEVER);
        lever.items.extend([2, 3].map(|palette| sector::Item {
            palette, depth: 0, attrs: Default::default(),
        }));
        add(lever);
    } else {
        for x in START.x - 3..=START.x {
            add(tile(TilePos { x, ..START }));
        }
    }
    add(entrance);
    add(tile(destination));
    let mut sectors: Vec<_> = tiles.into_iter().map(|((sx, sy), mut tiles)| {
        tiles.sort_by_key(|tile| (tile.y, tile.x));
        bundle::Sector { floor: START.floor, sx, sy, tiles }
    }).collect();
    sectors.sort_by_key(bundle::order);
    let bytes = writer::write(&manifest, &sectors, &Default::default())?;
    pins.digest = bundle::read(&bytes)?.digest;
    let mut pins = fixture::floor_pins(pins);
    pins.start = if native.is_some() { STAGING } else { START };
    Ok((bytes, pins))
}

async fn two_player_encounter(
    h: &Harness,
    deps: &Dependencies,
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: super::AdmittedSession,
    lever_placement: Vec<u8>,
    facts: &crate::map::facts::BundleFacts,
    case: Scenario,
) -> TestResult {
    use super::fixture::id;
    use crate::foundation::{CommandId, CommandRef, GameSessionId, OwnerDamageCommand};
    use crate::gameplay_transport::{
        encounter_phases,
        kill_reward::{DrainOutcome, KillSink, record_creature_kill},
    };
    use crate::gameplay_transport::connection::UseCommand;
    use oteryn_gameplay_encounters::bosses::phase_controller::arbaziloth::{BOSS, FORGEMASTER};
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
    const ENRAGED: &str = "oteryn:creature.enraged_arbaziloth";
    let first = admitted.runtime_actor.ok_or("first actor")?;
    let session = admitted.game_session_id;
    let other_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let admissions =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
    let first_lease = admissions
        .current_session_at(session)
        .await?
        .0
        .current_character_lease();
    for participant in [session, other_session] {
        super::qengine_outfit_stories_fixtures::seed_production_progression_context(
            h, owner, participant,
        ).await?;
    }
    owner.admit_progression_session(&mut admitted).await;
    assert!(owner.progression_binding(session).is_some());
    let mut observer = super::AdmittedSession {
        game_session_id: other_session,
        runtime_actor: None,
        ..admitted
    };
    owner.admit_progression_session(&mut observer).await;
    assert!(owner.progression_binding(other_session).is_some());
    let (seed_fence, revision) =
        super::qengine_outfit_stories_fixtures::seed_quest_revision(owner, other_session, 111)
            .await?;
    assert_eq!(seed_fence.expected_character_revision.get(), 1);
    assert_eq!(revision, 2);
    let mut import = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *import)
        .await?;
    for (track, value) in [
        ("hard_kills", 8_i64),
        ("kill_arbaziloth/questline", 2),
        ("questlog", 1),
        ("forgemaster_door/questline", 1),
    ] {
        let key = format!("{WICKED_TRACK}/{track}");
        let definition = owner
            .quest_catalogue
            .as_ref()
            .ok_or("wicked catalogue")?
            .track(&key)
            .ok_or("canonical wicked track")?;
        assert!((definition.min..=definition.max).contains(&value));
        let inserted = sqlx::query(
            "INSERT INTO game_character_quest_tracks
                (character_id, track_key, quest_key, value, committed_character_revision)
             SELECT character_id, $2, $3, $4, character_revision
             FROM game_character_roots WHERE character_id = encode($1, 'hex')::uuid
                AND character_revision = $5::text::numeric",
        )
        .bind(seed_fence.character_id.as_bytes().as_slice())
        .bind(key)
        .bind(&definition.quest)
        .bind(value)
        .bind(revision.to_string())
        .execute(&mut *import)
        .await?;
        assert_eq!(inserted.rows_affected(), 1);
    }
    import.commit().await?;
    let second_lease = admissions
        .current_session_at(other_session)
        .await?
        .0
        .current_character_lease();
    let native = owner.active_generation.and_then(|g| g.native_gameplay())
        .ok_or("production native policies")?;
    let mut runtime = owner.runtime.lock().await;
    native.install_companion_policies(&mut runtime).map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(other_session)
        .map_err(debug)?;
    let other = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime.initialize_pinned_test_position(other, MovementLocalPosition {
        x: i32::from(STAGING.x) + i32::from(matches!(case, Scenario::ReservedPad | Scenario::ReservedStart)),
        y: i32::from(STAGING.y) + 1, floor: 14,
    }).map_err(debug)?;
    runtime
        .bind_attacker_lease(first, session, first_lease)
        .map_err(debug)?;
    runtime
        .bind_attacker_lease(other, other_session, second_lease)
        .map_err(debug)?;
    owner
        .states
        .spell_states
        .lock()
        .await
        .initialize(
            &runtime,
            other,
            other_session,
            crate::gameplay_transport::actor_spell::tests::FACTS,
            (0, 0),
            owner.owner_now(),
        )
        .ok_or("second spell state")?;
    drop(runtime);
    let players = [(first, session), (other, other_session)];
    for (actor, session) in players {
        owner.refresh_quest_session(session, true).await;
        assert!(owner.refresh_source_party_presence(actor, session).await);
    }
    let fence = owner.current_quest_fence(session).await
        .map_err(|()| "Arbaziloth lever fence")?.ok_or("missing Arbaziloth lever fence")?;
    use std::sync::atomic::Ordering;
    use super::source_boss_handoff_fixtures::{
        PaidWireLeverFixture, active_cooldowns, assert_paid_handoff, assert_paid_receipt,
        recover_paid_wire_use,
    };
    use crate::durability::boss_encounter::SourceBossLever;
    let lever = SourceBossLever::Arbaziloth;
    if matches!(case, Scenario::WireRecovery) {
        admitted.item_fence = Some(fence.item_fence());
        return Box::pin(recover_paid_wire_use(
            h, owner, admitted, (other, other_session),
            PaidWireLeverFixture {
                placement: lever_placement,
                spare_pad: MovementLocalPosition { x: i32::from(STAGING.x), y: i32::from(STAGING.y) + 2, floor: 14 },
                destination: ARENA_ENTRY,
                lever,
            },
        )).await;
    }
    if matches!(case, Scenario::CarriedGroundEpoch | Scenario::PickupProjectionRetry) {
        let dropper = owner.current_quest_fence(other_session).await
            .map_err(|()| "Ground dropper fence")?.ok_or("missing Ground dropper fence")?;
        return container_moves_across_ground_changes(
            h, owner, first, fence.item_fence(), other, dropper.item_fence(), case,
        ).await;
    }
    if matches!(case, Scenario::Abandonment) {
        use crate::gameplay_transport::{capabilities::SelectedCapabilities, guild_intent::GuildReply};
        use oteryn_protocol_oteryn::boss_encounter::{
            BossCooldownEntry, CAPABILITY_BOSS_ENCOUNTER_V1, COMMAND_TYPE_BOSS_COOLDOWNS,
            encode_cooldown_list,
        };
        use oteryn_protocol_oteryn::read_varint;
        const COOLDOWN_KEY: &str = "oteryn:boss.arbaziloth";
        sqlx::query("INSERT INTO game_character_boss_cooldowns(character_id,boss_key,available_at,admission,reset_epoch)
                     SELECT character_id,$3,$4,game_session_id,0
                       FROM game_durability_reconnect_sessions
                      WHERE game_session_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid)")
            .bind(session.as_bytes().as_slice()).bind(other_session.as_bytes().as_slice())
            .bind(COOLDOWN_KEY).bind(i64::MAX).execute(&h.pool).await?;
        admitted.item_fence = Some(fence.item_fence());
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(), &[CAPABILITY_BOSS_ENCOUNTER_V1],
        ).ok_or("boss capability")?;
        let GuildReply::Payload(bytes) =
            owner.boss_cooldowns_command(admitted, 2, COMMAND_TYPE_BOSS_COOLDOWNS, &[]).await
        else {
            return Err("Arbaziloth cooldown page refused before the lever pull".into());
        };
        let mut cursor = 0;
        assert_eq!(read_varint(&bytes, &mut cursor)?, 8);
        let observed_at = read_varint(&bytes, &mut cursor)?;
        let available = BossCooldownEntry {
            boss_key: COOLDOWN_KEY.into(),
            available_at_unix_ms: 0,
        };
        let expected = encode_cooldown_list(observed_at, &[available], false).map_err(debug)?;
        assert_eq!(bytes, expected);
    }
    if matches!(case, Scenario::AdmissionAckLost) {
        owner.states.quest_callbacks.lose_source_boss_commit_ack.store(true, Ordering::Release);
    }
    if matches!(case, Scenario::PaidBeforePublication | Scenario::ResumePublication) {
        owner.states.quest_callbacks.interrupt_source_boss_before_projection.store(true, Ordering::Release);
    }
    if matches!(case, Scenario::BagRetry) {
        use crate::gameplay_transport::{
            item_move::{LoopMove, LoopMoveRefusal, LoopMoveResult, LoopTarget},
            item_view::ItemKey,
        };
        super::boss_activity_fixtures::seed_contention_move(h).await?;
        for (epoch, slot) in [(1, None), (2, Some(0))] {
            // Warm source classification before occupying the holder so the
            // move reaches the write retry, rather than the map-view read.
            let map = owner.bundle_map().ok_or("bag move map")?;
            let index = {
                let runtime = owner.runtime.lock().await;
                crate::gameplay_transport::item_ref_admission::pinned_index(&runtime, owner.active_generation)
            };
            assert!(crate::gameplay_transport::loop_move::loop_ground(owner, map.overlay.base(), index)
                .await.is_some(), "warm Ground projection before forcing write contention");
            let held = if slot.is_none() {
                Some(crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?)
            } else {
                None
            };
            let mut admission_lock = if slot.is_some() {
                let mut lock = h.pool.begin().await?;
                sqlx::query("LOCK TABLE game_durability_admission_account_guards IN ACCESS EXCLUSIVE MODE")
                    .execute(&mut *lock).await?;
                Some(lock)
            } else {
                None
            };
            let command = UseCommand {
                game_session_id: session,
                command_id: 90,
                item_fence: Some(fence.item_fence()),
            };
            let request = LoopMove {
                item: ItemKey::Instance(id(72)),
                count: None,
                target: LoopTarget::Container(ItemKey::Instance(id(71))),
                slot,
            };
            // Item MOVE reports a retryable outcome to its caller after giving
            // up the lane. Keep both kinds of contention in place to observe it.
            let first_attempt = owner.move_loop_item(first, command, request).await;
            if let Some(mut held) = held {
                assert!(matches!(first_attempt, LoopMoveResult::HolderBusy(_)), "{first_attempt:?}");
                assert_eq!(
                    held.return_to_pool_observed_until(
                        std::time::Instant::now() + crate::durability::DB_PASS_DEADLINE,
                    ).await,
                    sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle,
                );
            }
            if let Some(lock) = admission_lock.take() {
                assert_eq!(first_attempt, LoopMoveResult::Retry);
                lock.rollback().await?;
            }
            assert!(owner.spell_lane.try_acquire_unparked().is_some(),
                "the paused write retry must release the Channel lane used by STEP");
            owner.runtime.lock().await.record_control_loss(first, session,
                oteryn_gameplay_entities::carrier::ControlLossMark { epoch, grace_deadline: i64::MAX },
            ).map_err(debug)?;
            assert_eq!(
                owner.move_loop_item(first, command, request).await,
                LoopMoveResult::Refused(LoopMoveRefusal::Stale),
            );
            owner.runtime.lock().await.restore_control(first, session, epoch).map_err(debug)?;
            assert!(matches!(owner.committed_loop_move(first, command).await,
                crate::gameplay_transport::ReceiptOutcome::NotIssued));
        }
        return Ok(());
    }
    let periodic_due = if matches!(case, Scenario::PaidPeriodic) {
        use oteryn_gameplay_foundation::foundation::condition::{ApplicationFacts, ConditionDefinition};
        use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros};
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states.get_mut(&runtime, other, other_session).ok_or("peer spell state")?;
        state.restore_saved_vitals(1, 0);
        let poison = ConditionDefinition::new(
            "test.arbaziloth.lethal-poison",
            1,
            crate::domain::condition::ConditionValues::DamageOverTime {
                element: crate::domain::condition::DotElement::Poison,
                total_min: 20,
                total_max: 20,
                per_tick: 20,
                interval_ms: 1_000,
                delayed: true,
            },
        ).ok_or("lethal poison")?;
        let now = owner.owner_now().get().div_ceil(1_000) * 1_000;
        let root = GameplayDecisionRoot::from_bytes([102; 32]);
        let staged = state.stage_owned_test_conditions(&[poison], &ApplicationFacts {
            now,
            base_speed: 220,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &root,
            occurrence: DecisionOccurrenceId::from_bytes([102; 16]),
        }).ok_or("peer poison application")?;
        assert!(states.commit(&runtime, other, other_session, staged));
        Some(SemanticTimeMicros::from_micros(now + 1_000_000))
    } else {
        None
    };
    // AdmissionAckLost carries this pending USE into the STEP peer's driver.
    let use_lever = scenario_thread::pin_future(|| {
        owner.use_object(
            first,
            UseCommand {
                game_session_id: session,
                command_id: 1,
                item_fence: Some(fence.item_fence()),
            },
            WorldObjectTarget { placement: lever_placement.clone(), expected_revision: 0 },
        )
    });
    let outcome = if matches!(case, Scenario::ReservedPad | Scenario::ReservedStart | Scenario::PaidPeriodic) {
        use crate::gameplay_transport::quest_callbacks::SOURCE_BOSS_PAID;
        let barrier = std::sync::Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
        let using_lever = SOURCE_BOSS_PAID.scope(barrier.clone(), use_lever);
        tokio::pin!(using_lever);
        tokio::select! {
            outcome = &mut using_lever => return Err(format!(
                "lever ended before publication: {:?}", outcome.disposition,
            ).into()),
            () = barrier.0.notified() => {}
        }
        if let Some(due) = periodic_due {
            assert_eq!(active_cooldowns(h, lever).await?.len(), 2);
            let _ = owner.tick_spell_periodic_at(other, other_session, due).await;
            assert!(!owner.states.spell_states.lock().await.is_dead(other),
                "a paid reservation must defer a party member's lethal periodic damage");
            barrier.1.notify_one();
            assert_eq!(using_lever.await.disposition, UseDisposition::Committed);
            let runtime = owner.runtime.lock().await;
            assert_eq!(runtime.read_actor_position(other).map_err(debug)?.position(), ARENA_ENTRY);
            drop(runtime);
            let _ = owner.tick_spell_periodic_at(other, other_session, due).await;
            assert!(owner.states.spell_states.lock().await.is_dead(other),
                "the deferred lethal tick must run once publication releases the party");
            return Ok(());
        }
        assert_eq!(active_cooldowns(h, lever).await?.len(), 1);
        let (step, _) = owner.paced_step(other, other_session, StepDirection::West).await;
        assert_eq!(step.disposition, StepDisposition::Blocked);
        {
            let mut runtime = owner.runtime.lock().await;
            let pad = MovementLocalPosition {
                x: i32::from(STAGING.x), y: i32::from(STAGING.y) + 1, floor: 14,
            };
            let outside = MovementLocalPosition {
                x: i32::from(ARENA_EXIT.x), y: i32::from(ARENA_EXIT.y), floor: 14,
            };
            assert!(!owner.staff_relocate(&mut runtime, other, other_session, pad, false));
            assert!(!owner.staff_relocate(&mut runtime, other, other_session, ARENA_ENTRY, false));
            assert!(!owner.staff_relocate(&mut runtime, other, other_session, ARENA_ENTRY, true));
            assert!(!owner.staff_relocate(&mut runtime, first, session, outside, true));

            use crate::durability::character_last_position::{
                LastPositionCell, LastPositionKey, LastPositionRecord, StoredLastPosition,
            };
            use crate::gameplay_transport::last_position::AdmissionPosition;
            let pin = runtime.content_pin();
            let (frame, map, server) = (
                pin.frame_binding_digest(), runtime.map_revision_digest(), pin.server_artifact_digest(),
            );
            let saved = |cell: MovementLocalPosition| AdmissionPosition::Stored(StoredLastPosition {
                record: LastPositionRecord {
                    world_id: owner.world_id,
                    cell: LastPositionCell { x: cell.x, y: cell.y, floor: cell.floor },
                    coordinate_frame_digest: frame,
                    map_revision_digest: map,
                    server_artifact_digest: server,
                    vitals: None,
                    rest: None,
                },
                key: LastPositionKey { character_lease_generation: 1, write_sequence: 1 },
            });
            let reserved_start = matches!(case, Scenario::ReservedStart);
            assert_eq!(owner.states.quest_callbacks.source_boss_reserves_position(runtime.respawn_position()), reserved_start);
            if reserved_start {
                let login = crate::foundation::GameSessionId::decode(&id(200)).map_err(debug)?;
                let reservation = runtime.reserve_fresh_session(login).map_err(debug)?;
                let newcomer = runtime.commit_fresh_session(reservation).map_err(debug)?;
                let blocked = MovementLocalPosition { floor: outside.floor + 1, ..outside };
                for placement in [AdmissionPosition::FirstLogin, saved(blocked)] {
                    assert!(owner.initialize_admitted_position(&mut runtime, newcomer, login, &placement)
                        .await.is_err(), "the only fallback is the reserved start");
                    assert!(runtime.read_actor_position(newcomer).is_err(),
                        "a refused entry must leave the actor unpositioned");
                }
                owner.initialize_admitted_position(&mut runtime, newcomer, login, &saved(outside))
                    .await.map_err(debug)?;
                assert_eq!(runtime.read_actor_position(newcomer).map_err(debug)?.position(), outside);
            } else {
                for (saved_cell, seed) in [(pad, 200), (ARENA_ENTRY, 201)] {
                    let login = crate::foundation::GameSessionId::decode(&id(seed)).map_err(debug)?;
                    let reservation = runtime.reserve_fresh_session(login).map_err(debug)?;
                    let newcomer = runtime.commit_fresh_session(reservation).map_err(debug)?;
                    owner.initialize_admitted_position(&mut runtime, newcomer, login, &saved(saved_cell))
                        .await.map_err(debug)?;
                    let landed = runtime.read_actor_position(newcomer).map_err(debug)?.position();
                    assert_ne!(landed, saved_cell, "first entry must avoid the paid reservation");
                }
            }
        }
        barrier.1.notify_one();
        assert_eq!(using_lever.await.disposition, UseDisposition::Committed);
        assert_eq!(owner.runtime.lock().await.read_actor_position(first).map_err(debug)?.position(), ARENA_ENTRY);
        // The same pad becomes traversable after publication releases it.
        let (step, _) = owner.paced_step(other, other_session, StepDirection::West).await;
        assert_eq!(step.disposition, StepDisposition::Moved);
        return Ok(());
    } else if matches!(case, Scenario::StaleCharge | Scenario::StaleLiveCharge) {
        use crate::gameplay_transport::quest_callbacks::PRE_SOURCE_BOSS_CHARGE;
        use std::sync::Arc;
        let barrier = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
        let using_lever = PRE_SOURCE_BOSS_CHARGE.scope(barrier.clone(), use_lever);
        tokio::pin!(using_lever);
        tokio::select! {
            outcome = &mut using_lever => return Err(format!(
                "lever ended before payment: {:?}", outcome.disposition,
            ).into()),
            () = barrier.0.notified() => {}
        }
        assert!(
            owner.runtime.try_lock().is_ok(),
            "another Channel turn can run before payment"
        );
        assert!(
            owner.states.spell_states.try_lock().is_ok(),
            "payment releases spell state"
        );
        assert!(
            owner.runtime.try_lock().is_ok(),
            "world observations continue before payment"
        );
        assert!(
            owner.states.spell_states.try_lock().is_ok(),
            "spell observations continue before payment"
        );
        assert!(
            active_cooldowns(h, lever).await?.is_empty(),
            "staging and the lever reservation must precede payment"
        );
        if matches!(case, Scenario::StaleLiveCharge) {
            owner.runtime.lock().await.record_control_loss(other, other_session,
                oteryn_gameplay_entities::carrier::ControlLossMark { epoch: 1, grace_deadline: i64::MAX },
            ).map_err(debug)?;
        } else {
            // Advance the peer's actual durable generation after the party fences
            // were captured, before charging.
            let changed = sqlx::query(
                "UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1
                  WHERE game_session_id=encode($1,'hex')::uuid AND session_state=2",
            )
            .bind(other_session.as_bytes().as_slice())
            .execute(&h.pool)
            .await?;
            assert_eq!(changed.rows_affected(), 1);
        }
        barrier.1.notify_one();
        using_lever.await
    } else if matches!(case, Scenario::AdmissionAckLost) {
        use crate::gameplay_transport::{
            connection::{ControllerBinding, FirstEntryOutcome},
            quest_callbacks::SOURCE_BOSS_PAID,
        };
        use std::{sync::Arc, time::Duration};

        let current = crate::gameplay_transport::AdmissionRetryBudget::for_root(&other_session, owner.root)
            .retry_durability("doomforge_current_step_peer", || admissions.current_session_at(other_session))
            .await?
            .0;
        observer.item_fence = crate::gameplay_transport::item_fence_of(current);
        let account_id: Vec<u8> = sqlx::query_scalar(
            "SELECT uuid_send(account_id) FROM game_durability_reconnect_sessions
             WHERE game_session_id=encode($1,'hex')::uuid",
        ).bind(other_session.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        observer.controller = Some(ControllerBinding {
            transport: current.current_transport().ok_or("STEP peer transport")?,
            account_id: account_id.try_into().map_err(|_| "STEP peer account id")?,
        });
        observer.runtime_actor = Some(other);
        observer.first_entry = FirstEntryOutcome::Positioned;
        observer.continuity.connection_generation = current.current_connection_generation().get();
        observer.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(), &[6, 13],
            ).ok_or("STEP peer capabilities")?;
        let owner = &*owner;
        scenario_thread::pin_future(|| super::source_boss_handoff_fixtures::with_step_peer(
            owner, observer, async move |mut peer| {
                // The deferred trigger runs after live staging. Exempt its
                // artificial advisory lock from the production 1 ms lock timeout.
                // The fixture's SQL pass still has a transaction deadline.
                sqlx::raw_sql(
                    "CREATE FUNCTION test_wait_source_boss_commit() RETURNS trigger LANGUAGE plpgsql AS $$
                     BEGIN
                         PERFORM set_config('lock_timeout', '0', true);
                         PERFORM pg_advisory_xact_lock(46023);
                         RETURN NEW;
                     END $$;
                     CREATE CONSTRAINT TRIGGER test_wait_source_boss_commit
                     AFTER INSERT ON game_source_boss_admissions DEFERRABLE INITIALLY DEFERRED
                     FOR EACH ROW EXECUTE FUNCTION test_wait_source_boss_commit()",
                ).execute(&h.pool).await?;
                let mut blocker = h.pool.begin().await?;
                let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()").fetch_one(&mut *blocker).await?;
                sqlx::query("SELECT pg_advisory_xact_lock(46023)").execute(&mut *blocker).await?;
                owner.root.await_ready().await?;
                let _sql_budget = h.root.boot_pass_deadline(Duration::from_secs(10));
                let paid = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
                let use_lever = SOURCE_BOSS_PAID.scope(paid.clone(), use_lever);
                tokio::pin!(use_lever);
                let observe = async {
                    super::boss_activity_fixtures::wait_for_blocked_query(&h.pool, pid).await?;
                    TestResult::Ok(tokio::time::timeout(
                        Duration::from_millis(250),
                        owner.observe_channel_entities(other),
                    ).await.is_ok_and(|entities| entities.is_some()))
                };
                let observed = tokio::select! {
                    outcome = &mut use_lever => return Err(format!(
                        "lever ended before its COMMIT wait: {:?}", outcome.disposition,
                    ).into()),
                    result = observe => result?,
                };
                assert!(observed, "entity observation must complete while COMMIT is blocked");
                let permit = owner.spell_lane.try_acquire_unparked();
                assert!(permit.is_some(), "the Channel lane stays free during boss COMMIT");
                drop(permit);
                let step = async {
                    for command_id in observer.continuity.next_command_id..observer.continuity.next_command_id + 2 {
                        let refused = peer.step(StepDirection::East).await?;
                        assert_eq!(refused.command_id, command_id);
                        assert_eq!(refused.status, oteryn_protocol_oteryn::CommandStatus::Rejected);
                        assert_eq!(refused.disposition, StepDisposition::Rejected);
                        assert_eq!(refused.step_wait_ms, 0);
                        assert!(refused.world_spatial_delta.is_none());
                    }
                    TestResult::Ok(())
                };
                tokio::select! {
                    outcome = &mut use_lever => return Err(format!(
                        "lever ended before the party STEP refusals: {:?}", outcome.disposition,
                    ).into()),
                    result = step => result?,
                }
                let turn = owner.turn_actor(other, other_session, StepDirection::East);
                tokio::pin!(turn);
                let during_commit = std::future::poll_fn(|cx| {
                    std::task::Poll::Ready(std::future::Future::poll(turn.as_mut(), cx))
                }).await;
                assert!(during_commit.is_pending(), "the original TURN must wait for publication");
                // Keep the runtime unavailable through receipt recovery, then
                // drive the original command window past expiry on the test clock.
                let runtime = owner.runtime.lock().await;
                blocker.rollback().await?;
                tokio::select! {
                    outcome = &mut use_lever => return Err(format!(
                        "lever ended before its paid receipt was recovered: {:?}", outcome.disposition,
                    ).into()),
                    () = paid.0.notified() => {}
                }
                tokio::time::pause();
                tokio::time::advance(crate::gameplay_transport::COMMAND_HOLDER_WINDOW).await;
                tokio::time::resume();
                paid.1.notify_one();
                let before_publication = std::future::poll_fn(|cx| {
                    std::task::Poll::Ready(std::future::Future::poll(use_lever.as_mut(), cx))
                }).await;
                assert!(before_publication.is_pending(), "the paid lever must wait for the runtime");
                drop(runtime);
                let outcome = use_lever.await;
                assert!(turn.await, "the original TURN must succeed after publication");
                assert_eq!(
                    owner.runtime.lock().await.read_actor_position(other).map_err(debug)?.facing(),
                    Some(crate::foundation::MovementFacing::East),
                );
                Ok(outcome)
            },
        )).await?
    } else if matches!(case, Scenario::Abandonment) {
        super::boss_activity_fixtures::seed_contention_move(h).await?;
        let mut blocker = h.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar(
            "SELECT pg_backend_pid() FROM game_world_reset_active
             WHERE world_id=encode($1,'hex')::uuid FOR UPDATE",
        ).bind(fence.runtime_scope.world_id().as_bytes().as_slice()).fetch_one(&mut *blocker).await?;
        let contention = super::boss_activity_fixtures::SqlContention::new("source_boss_admission");
        let use_lever = contention.observe(use_lever);
        tokio::pin!(use_lever);
        let free = tokio::select! {
            outcome = &mut use_lever => return Err(format!(
                "lever ended before its reset lock wait: {:?}", outcome.disposition,
            ).into()),
            waiting = contention.wait(&h.pool, pid) => {
                waiting?;
                owner.runtime.try_lock().is_ok()
            }
        };
        let move_item = super::boss_activity_fixtures::move_contention_item(
            owner, first, fence.item_fence(),
        );
        tokio::select! {
            outcome = &mut use_lever => return Err(format!(
                "lever ended while the reset pointer was locked: {:?}", outcome.disposition,
            ).into()),
            result = move_item => result?,
        }
        blocker.rollback().await?;
        contention.resume();
        assert!(free, "Arbaziloth cooldown admission must leave the Channel runtime available");
        use_lever.await
    } else {
        use_lever.await
    };
    if matches!(case, Scenario::PaidBeforePublication | Scenario::StaleCharge | Scenario::StaleLiveCharge) {
        assert_eq!(outcome.disposition, UseDisposition::Rejected);
        assert!(!owner.states.quest_callbacks.interrupt_source_boss_before_projection.load(Ordering::Acquire));
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert!(states.encounter_phases.active.lock().map_err(|_| "phases")?.is_empty());
            assert!(runtime.positioned_actor_census().map_err(debug)?.iter().all(
                |(_, _, session)| session.is_some(),
            ));
            for ((actor, _), y) in players.into_iter().zip(STAGING.y..=STAGING.y + 1) {
                let position = runtime.read_actor_position(actor).map_err(debug)?.position();
                assert_eq!((position.x, position.y), (i32::from(STAGING.x), i32::from(y)));
            }
        }
        let key = bundle::placement_key(LEVER.floor, LEVER.x, LEVER.y, 2).ok_or("lever key")?;
        assert_eq!(crate::map::view::MapFacts::object_revision(facts, key), 0);
        if matches!(case, Scenario::StaleCharge | Scenario::StaleLiveCharge) {
            assert!(active_cooldowns(h, lever).await?.is_empty());
            let admissions: i64 = sqlx::query_scalar("SELECT count(*) FROM game_source_boss_admissions")
                .fetch_one(&h.pool).await?;
            assert_eq!(admissions, 0, "the stale party cannot be charged");
            return Ok(());
        }
        let peer = owner
            .current_quest_fence(other_session)
            .await
            .map_err(|()| "peer fence")?
            .ok_or("missing peer fence")?;
        return assert_paid_handoff(
            h,
            deps,
            owner,
            lever,
            vec![fence.item_fence(), peer.item_fence()],
            false,
        )
        .await;
    }
    if matches!(case, Scenario::ResumePublication) {
        assert_eq!(outcome.disposition, UseDisposition::Rejected);
        {
            let mut runtime = owner.runtime.lock().await;
            let observer_session = GameSessionId::decode(&id(237)).map_err(debug)?;
            let slot = runtime.reserve_fresh_session(observer_session).map_err(debug)?;
            let observer = runtime.commit_fresh_session(slot).map_err(debug)?;
            runtime.initialize_pinned_test_position(observer, MovementLocalPosition {
                x: 80, y: 80, floor: 7,
            }).map_err(debug)?;
            let mut states = owner.states.spell_states.lock().await;
            let now = owner.owner_now();
            states.initialize(&runtime, observer, observer_session,
                crate::gameplay_transport::actor_spell::tests::FACTS, (0, 0), now)
                .ok_or("observer spell state")?;
            let now = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get());
            let health = states.get(&runtime, other, other_session).ok_or("peer state")?.vitals().health;
            assert!(states.apply_creature_damage_native(&runtime, other, other_session, health, now).is_none());
            assert_eq!(states.get(&runtime, other, other_session).ok_or("peer state")?.vitals().health, health);
            let hit = states.apply_creature_damage_native(&runtime, observer, observer_session, 1, now)
                .ok_or("unrelated creature hit")?;
            assert_eq!(hit.damage.applied, 1);
        }
        assert!(owner.reconcile_quest_callbacks(other_session).await);
        assert!(owner.reconcile_quest_callbacks(session).await);
        assert_eq!(active_cooldowns(h, lever).await?.len(), 2);
    } else {
        assert_eq!(outcome.disposition, UseDisposition::Committed, "production Arbaziloth lever");
    }
    if matches!(case, Scenario::AdmissionAckLost) {
        assert!(!owner.states.quest_callbacks.lose_source_boss_commit_ack.load(Ordering::Acquire));
        let cooldowns = active_cooldowns(h, lever).await?;
        assert_eq!(cooldowns.len(), 2);
        assert_eq!(cooldowns[0].1, cooldowns[1].1, "replay retains the same paid admission");
        assert_eq!(cooldowns[0].2, cooldowns[1].2, "replay retains both deadlines");
        let admission = cooldowns[0].1.as_slice().try_into()?;
        assert_paid_receipt(h, &admission).await?;
    }
    if matches!(case, Scenario::HardWin) {
        // Complete the prior win's persisted count after admitting the current
        // fight. The following real lethal settlement must choose the unlock.
        let (_, saved_revision) =
            super::qengine_outfit_stories_fixtures::seed_quest_revision(owner, other_session, 112).await?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica").execute(&mut *tx).await?;
        let changed = sqlx::query(
            "UPDATE game_character_quest_tracks t SET value=9, committed_character_revision=r.character_revision
               FROM game_character_roots r WHERE t.character_id=r.character_id
                 AND t.character_id=encode($1,'hex')::uuid AND t.track_key=$2
                 AND r.character_revision=$3::text::numeric AND t.value=8",
        )
        .bind(second_lease.character_id().as_bytes().as_slice())
        .bind(format!("{WICKED_TRACK}/hard_kills"))
        .bind(saved_revision.to_string())
        .execute(&mut *tx).await?;
        assert_eq!(changed.rows_affected(), 1);
        tx.commit().await?;
    }
    let rod = oteryn_gameplay_items::fishing::FISHING_ROD;
    if matches!(case, Scenario::HardWin) {
        super::item_look_fixtures::seed_main_backpack(h, &[(rod, 1)]).await?;
    }
    let queue = owner.states.attack.lock().await.kills().clone();
    let mut runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    for (actor, _) in players {
        assert_eq!(runtime.read_actor_position(actor).map_err(debug)?.position(), ARENA_ENTRY);
    }
    let census = runtime.positioned_actor_census().map_err(debug)?;
    let spawned = |key: &str| {
        census.iter().find_map(|(actor, _, _)| {
            runtime
                .matches_live_creature_identity(*actor, key.as_bytes())
                .then_some(*actor)
        })
    };
    let boss = spawned(BOSS).ok_or("normal Arbaziloth spawned by lever")?;
    let forgemaster = spawned(FORGEMASTER).ok_or("Forgemaster spawned by lever")?;
    assert_eq!(
        runtime.companion_snapshot(forgemaster).map_err(debug)?.health,
        10_500
    );
    if matches!(case, Scenario::PaidAfterPublication) {
        assert_eq!(states.encounter_phases.active.lock().map_err(|_| "phases")?.len(), 1);
        let key = bundle::placement_key(LEVER.floor, LEVER.x, LEVER.y, 2).ok_or("lever key")?;
        assert_eq!(crate::map::view::MapFacts::object_revision(facts, key), 1);
        drop(states);
        drop(runtime);
        let peer = owner
            .current_quest_fence(other_session)
            .await
            .map_err(|()| "published peer fence")?
            .ok_or("missing published peer fence")?;
        return assert_paid_handoff(
            h,
            deps,
            owner,
            lever,
            vec![fence.item_fence(), peer.item_fence()],
            false,
        )
        .await;
    }
    if matches!(case, Scenario::AdmissionAckLost | Scenario::ResumePublication) {
        assert_eq!(states.encounter_phases.active.lock().map_err(|_| "phases")?.len(), 1);
        assert_eq!(census.iter().filter(|(actor, _, _)|
            runtime.matches_live_creature_identity(*actor, BOSS.as_bytes())
        ).count(), 1);
        return Ok(());
    }
    if matches!(case, Scenario::FireDeadline) {
        let raised_at = owner.owner_ms() * 1_000;
        raise_shield(&mut runtime, boss, raised_at, b"nrwicked-owner-fire")?;
        drop(states);
        drop(runtime);
        let mut states = owner.states.spell_states.lock().await;
        let first_ai_pass = raised_at + 1_000_000;
        states.next_monster_ai_pass_us = first_ai_pass;
        // The encounter's next observation precedes the next melee swing pass.
        states.monster_melee.next_swing_pass_us = first_ai_pass + 1_000_000;
        drop(states);
        use super::srx3_native_source_cast_fixtures::{
            drain_ready_monster_melee_at, settle_monster_melee_at_until,
        };
        assert!(
            settle_monster_melee_at_until(owner, first_ai_pass, async || {
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .next_monster_ai_pass_us
                    > first_ai_pass
            })
            .await?,
            "the first periodic encounter turn must run"
        );
        let fire_at = raised_at + 1_500_000;
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert!(states.next_monster_ai_pass_us > fire_at);
            assert_eq!(states.next_monster_ai_due_us(&runtime), fire_at);
        }
        drain_ready_monster_melee_at(owner, fire_at - 1).await?;
        assert_eq!(
            purple_fire_count(facts),
            0,
            "fire waits for the shield deadline"
        );
        drain_ready_monster_melee_at(owner, fire_at).await?;
        assert_eq!(
            purple_fire_count(facts),
            1,
            "the owner publishes fire between AI passes"
        );
        return Ok(());
    }
    if matches!(case, Scenario::ReconnectGrace) {
        let closed = crate::map::floor::BundleDoors(facts);
        let previous = runtime.read_actor_position(other).map_err(debug)?;
        let staging = MovementLocalPosition { x: i32::from(STAGING.x), y: i32::from(STAGING.y) + 1, floor: 14 };
        let proof = crate::map::floor::prepare_quest_callback_teleport(
            &runtime, owner.movement_cells(), other, other_session, previous, staging, false, &closed,
        ).map_err(debug)?;
        runtime.commit_quest_relocation(vec![proof], || true).map_err(debug)?;
        drop(states);
        drop(runtime);
        return exercise_reconnect_grace(h, owner, admitted, boss, forgemaster).await;
    }
    let boss_home = runtime.read_actor_position(boss).map_err(debug)?.position();
    let purple_fire = || {
        facts
            .movement_item_entries()
            .into_iter()
            .filter_map(|(at, entry)| (entry.facts.appearance_id == 49362).then_some(at))
            .collect::<Vec<_>>()
    };
    let mut rod_command_id = 100;
    for phase in 0..4 {
        let raised_at = owner.owner_ms() * 1_000;
        raise_shield(
            &mut runtime,
            boss,
            raised_at,
            format!("nrwicked-party-{phase}").as_bytes(),
        )?;
        encounter_phases::tick(&mut runtime, &states, raised_at);
        assert!(
            purple_fire().is_empty(),
            "the first tick precedes the fire deadline"
        );
        encounter_phases::tick(&mut runtime, &states, raised_at + 1_499_000);
        assert!(purple_fire().is_empty(), "fire waits for the source delay");
        let fire_at = raised_at + 1_500_000;
        encounter_phases::tick(&mut runtime, &states, fire_at);
        let [fire]: [TilePos; 1] = purple_fire()
            .try_into()
            .map_err(|_| "expected exactly one production purple fire per shield")?;
        if matches!(case, Scenario::Abandonment) {
            let expires = owner.owner_now().get() + 20 * 60 * 1_000_000;
            encounter_phases::tick(&mut runtime, &states, expires);
            assert!(!runtime.contains_live_creature(boss));
            assert!(!runtime.contains_live_creature(forgemaster));
            assert!(purple_fire().is_empty());
            assert!(states.encounter_phases.active.lock().map_err(|_| "phases")?.is_empty());
            let exit = MovementLocalPosition { x: i32::from(ARENA_EXIT.x), y: i32::from(ARENA_EXIT.y), floor: 14 };
            for (actor, _) in players {
                assert_eq!(runtime.read_actor_position(actor).map_err(debug)?.position(), exit);
            }
            return_to_staging(owner, &mut runtime, facts, players)?;
            drop(states);
            drop(runtime);

            let cooldowns: Vec<(String, i64)> = sqlx::query_as(
                "SELECT reset_epoch::text, available_at-floor(extract(epoch FROM clock_timestamp())*1000)::bigint
                   FROM game_character_boss_cooldowns WHERE boss_key='oteryn:boss.arbaziloth'",
            ).fetch_all(&h.pool).await?;
            assert_eq!(cooldowns.len(), 2);
            let admission_epoch = owner.reset_epoch.to_string();
            assert!(
                cooldowns.iter().all(|(epoch, ms)| {
                    epoch == &admission_epoch && (71_990_000..=72_000_000).contains(ms)
                }),
                "new cooldowns must retain admission epoch {admission_epoch}: {cooldowns:?}"
            );
            let key = bundle::placement_key(LEVER.floor, LEVER.x, LEVER.y, 2).ok_or("lever key")?;
            let revision = crate::map::view::MapFacts::object_revision(facts, key);
            let target = WorldObjectTarget { placement: lever_placement.clone(), expected_revision: revision };
            let retry = |nonce| UseCommand {
                game_session_id: session, command_id: nonce, item_fence: Some(fence.item_fence()),
            };
            let action_window = crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN;
            owner.clock_origin = owner.clock_origin.checked_sub(action_window)
                .ok_or("Doomforge action clock")?;
            assert_eq!(owner.use_object(first, retry(2), target.clone()).await.disposition,
                UseDisposition::Rejected, "the cooldown applies to a fresh lever use after the room clears");
            sqlx::query("UPDATE game_character_boss_cooldowns SET available_at=1 WHERE boss_key='oteryn:boss.arbaziloth'")
                .execute(&h.pool).await?;
            owner.clock_origin = owner.clock_origin.checked_sub(action_window)
                .ok_or("Doomforge action clock")?;
            assert_eq!(owner.use_object(first, retry(3), target).await.disposition,
                UseDisposition::Committed, "the encounter registry released the expired attempt");
            let mut runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            return_to_staging(owner, &mut runtime, facts, players)?;
            encounter_phases::tick(&mut runtime, &states, owner.owner_now().get());
            assert!(states.encounter_phases.active.lock().map_err(|_| "phases")?.is_empty(),
                "leaving the room retires the next attempt before its deadline");
            assert!(!runtime.positioned_actor_census().map_err(debug)?.into_iter().any(
                |(actor, _, _)| runtime.matches_live_creature_identity(actor, BOSS.as_bytes())
                    || runtime.matches_live_creature_identity(actor, FORGEMASTER.as_bytes()),
            ));
            return Ok(());
        }
        let before = runtime.read_actor_position(boss).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_creature_relocation(
                boss,
                before,
                MovementLocalPosition {
                    x: i32::from(fire.x),
                    y: i32::from(fire.y),
                    floor: -i16::from(fire.floor),
                },
            )
            .map_err(debug)?;
        encounter_phases::tick(&mut runtime, &states, fire_at);
        assert!(
            purple_fire().is_empty(),
            "boss crossing consumes purple fire"
        );

        // Keep the boss within far-USE range of the player at the arena entry.
        let before = runtime.read_actor_position(boss).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_creature_relocation(
                boss,
                before,
                MovementLocalPosition {
                    y: ARENA_ENTRY.y - 2,
                    ..ARENA_ENTRY
                },
            )
            .map_err(debug)?;
        let visible = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|entry| entry.actor == boss)
            .ok_or("visible Arbaziloth")?;
        let intent = oteryn_protocol_oteryn::world_object::UseIntent {
            target: oteryn_protocol_oteryn::world_object::UseTarget::Item(
                std::num::NonZeroU64::new(2).ok_or("rod handle")?,
            ),
            use_with: Some(oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                identity: boss.placement_identity(),
                generation: visible.generation,
            }),
            use_with_map_item: None,
            use_with_position: None,
        };
        drop(states);
        drop(runtime);
        owner.clock_origin -= std::time::Duration::from_millis(1_500);
        let mut cracked = false;
        for _ in 0..16 {
            rod_command_id += 1;
            let outcome = owner
                .use_soul_war_source_items(
                    first,
                    UseCommand {
                        game_session_id: session,
                        command_id: rod_command_id,
                        item_fence: Some(fence.item_fence()),
                    },
                    intent.clone(),
                    Some(crate::gameplay_transport::item_view::ItemKey::Instance(id(
                        71,
                    ))),
                    None,
                )
                .await
                .map_err(|()| "rod use authority")?
                .ok_or("carried fishing rod use")?;
            match outcome.disposition {
                UseDisposition::Committed => {
                    cracked = true;
                    break;
                }
                UseDisposition::NotPossible => {
                    // The source 50% roll may refuse; advance the real item-use gate.
                    owner.clock_origin -= std::time::Duration::from_secs(1);
                }
                other => return Err(format!("rod use returned {other:?}").into()),
            }
        }
        assert!(cracked, "the carried fishing rod lowers the cracked shield");
        runtime = owner.runtime.lock().await;
        states = owner.states.spell_states.lock().await;
        let before = runtime.read_actor_position(boss).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_creature_relocation(boss, before, boss_home)
            .map_err(debug)?;
    }
    encounter_phases::tick(&mut runtime, &states, owner.owner_now().get() + 3_000_000);
    let enraged = runtime
        .positioned_actor_census()
        .map_err(debug)?
        .into_iter()
        .map(|(actor, _, _)| actor)
        .find(|actor| runtime.matches_live_creature_identity(*actor, ENRAGED.as_bytes()))
        .ok_or("enraged replacement")?;
    assert!(!runtime.contains_live_creature(boss));
    assert!(!runtime.contains_live_creature(forgemaster));
    let observed = owner.owner_now();
    let now = observed.get() / 1000;
    let health = runtime.companion_snapshot(enraged).map_err(debug)?.health;
    assert_eq!(health, 360_000);
    for (actor, session, damage) in [(other, other_session, health / 4), (first, session, health - health / 4)] {
        runtime
            .borrow_exact_actor_commit_at(now)
            .commit_damage_for_bound_attacker(
                enraged,
                actor,
                CommandRef::new(session, CommandId::new(1).map_err(debug)?),
                0,
                OwnerDamageCommand {
                    target: ENRAGED.as_bytes(),
                    occurrence: session.as_bytes(),
                    binding: b"nrwicked-admitted-damage",
                    damage,
                },
            )
            .map_err(debug)?;
    }
    for _ in 0..2 {
        record_creature_kill(
            &mut runtime,
            KillSink {
                prey: Some(&states),
                activity: &[],
                queue: &queue,
                rewards: native.reward_table(),
                charms: None,
            },
            enraged,
            crate::combat::CapturedRewardPrincipal {
                character: first_lease.character_id(),
                lease_generation: first_lease.generation(),
                session,
                actor: first,
            },
            now,
            Some(observed),
        );
    }
    drop(states);
    drop(runtime);
    assert_eq!(
        owner.drain_kill_rewards(session).await,
        DrainOutcome::Drained
    );
    let base_xp: i64 = sqlx::query_scalar(
        "SELECT r.base_xp FROM game_party_kill_xp_receipts r
          JOIN game_party_kill_xp_members m USING (death_key)
          JOIN game_character_xp_receipts x USING (reward_occurrence_id)
          WHERE r.creature_key=$1 AND m.character_id=encode($2,'hex')::uuid",
    )
        .bind(ENRAGED)
        .bind(first_lease.character_id().as_bytes().as_slice())
        .fetch_one(&h.pool).await?;
    assert_eq!(base_xp, 500_000);
    let corpse: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_mint_receipts r
          JOIN game_item_instances i USING (item_instance_id)
          WHERE i.definition_production_key='oteryn:item.tibia.i50029' AND r.materialized_at IS NOT NULL",
    ).fetch_one(&h.pool).await?;
    assert_eq!(corpse, 1);
    let paid_coin_loot: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT definition_production_key) FROM game_boss_reward_items
          WHERE definition_production_key IN ('oteryn:item.tibia.i3043','oteryn:item.tibia.i3035')",
    ).fetch_one(&h.pool).await?;
    assert_eq!(paid_coin_loot, 2, "the hard-mode coin rows are settled into private loot");
    for (lease, hard_kills, door_stage) in [(first_lease, 1, 1), (second_lease, 10, 2)] {
        let character = oteryn_gameplay_domain::domain::CharacterId::from_bytes(
            *lease.character_id().as_bytes(),
        )
        .map_err(debug)?;
        let rows = owner
            .root
            .read_character_quest_state(owner.character, character)
            .await
            .map_err(debug)?;
        assert_eq!(
            rows.tracks().get(&format!("{WICKED_TRACK}/hard_kills")),
            Some(&hard_kills)
        );
        assert_eq!(
            rows.tracks()
                .get(&format!("{WICKED_TRACK}/kill_arbaziloth/questline")),
            Some(&2)
        );
        assert_eq!(
            rows.tracks().get(&format!("{WICKED_TRACK}/questlog")),
            Some(&1)
        );
        assert_eq!(
            rows.tracks().get(&format!("{WICKED_TRACK}/forgemaster_door/questline")),
            Some(&door_stage)
        );
    }
    {
        let mut runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        encounter_phases::tick(&mut runtime, &states, owner.owner_now().get() + 20 * 60 * 1_000_000);
        for (actor, _) in players {
            assert_eq!(runtime.read_actor_position(actor).map_err(debug)?.position(), ARENA_ENTRY);
        }
    }
    for (actor, session) in players {
        for direction in std::iter::repeat_n(StepDirection::East, 6)
            .chain(std::iter::repeat_n(StepDirection::North, 10))
            .chain(std::iter::once(StepDirection::East))
        {
            owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(1))
                .ok_or("Doomforge movement clock")?;
            let (outcome, _) = owner.paced_step(actor, session, direction).await;
            assert_eq!(outcome.disposition, StepDisposition::Moved);
        }
        let at = owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        assert_eq!(
            (at.x, at.y, at.floor),
            (i32::from(FORGE.x), i32::from(FORGE.y), 14)
        );
    }
    Ok(())
}

fn return_to_staging(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    facts: &crate::map::facts::BundleFacts,
    players: [(crate::foundation::ExactActorRef, crate::foundation::GameSessionId); 2],
) -> TestResult {
    let closed = crate::map::floor::BundleDoors(facts);
    let mut proofs = Vec::new();
    for ((actor, session), y) in players.into_iter().zip(STAGING.y..=STAGING.y + 1) {
        let previous = runtime.read_actor_position(actor).map_err(debug)?;
        let staging = MovementLocalPosition { x: i32::from(STAGING.x), y: i32::from(y), floor: 14 };
        proofs.push(crate::map::floor::prepare_quest_callback_teleport(
            runtime, owner.movement_cells(), actor, session, previous, staging, false, &closed,
        ).map_err(debug)?);
    }
    runtime.commit_quest_relocation(proofs, || true).map_err(debug)?;
    Ok(())
}


fn raise_shield(
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    boss: crate::foundation::ExactActorRef,
    raised_at_us: u64,
    occurrence: &[u8],
) -> TestResult {
    let health = runtime.companion_snapshot(boss).map_err(debug)?.health;
    let binding = [occurrence, b"\0damage"].concat();
    runtime
        .borrow_exact_actor_commit_at(raised_at_us / 1_000)
        .commit_damage(
            boss,
            crate::foundation::OwnerDamageCommand {
                target: b"oteryn:creature.arbaziloth",
                occurrence,
                binding: &binding,
                damage: health,
            },
        )
        .map_err(debug)?;
    assert!(
        runtime
            .arbaziloth_shields(boss)
            .is_some_and(|shield| shield.needs_fire())
    );
    Ok(())
}

fn purple_fire_count(facts: &oteryn_gameplay_world::map::facts::BundleFacts) -> usize {
    facts
        .movement_item_entries()
        .into_iter()
        .filter(|(_, entry)| entry.facts.appearance_id == 49362)
        .count()
}

async fn exercise_reconnect_grace(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: super::AdmittedSession,
    boss: crate::foundation::ExactActorRef,
    forgemaster: crate::foundation::ExactActorRef,
) -> TestResult {
    use crate::foundation::{AuthenticatedTransportRefV1, ControlLossMark, GameSessionState};
    use crate::gameplay_transport::{
        connection::{ControlLossResult, FirstEntryOutcome, GraceExpiryResult, ResumeAttempt},
        resume::PRE_RESTORE_TEST_BARRIER,
    };
    use std::sync::Arc;
    use std::time::Duration;

    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("Arbaziloth player")?;
    let store = super::FreshAdmissionStore::from_root(h.root.clone());
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence =
        crate::gameplay_transport::item_fence_of(store.current_session_at(session).await?.0);
    owner.states.command_ingress.admit(session);
    assert_eq!(
        owner.lose_control(admitted, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let mark = owner
        .runtime
        .lock()
        .await
        .player_control_facts(actor, session)
        .map_err(debug)?
        .control_loss
        .ok_or("Arbaziloth retained loss")?;
    assert!(owner.runtime.lock().await.contains_live_creature(boss));

    let token = super::house_transfer_fixtures::RecoverySource::token(93)?;
    let barrier = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
    let resuming = PRE_RESTORE_TEST_BARRIER.scope(
        barrier.clone(),
        owner.resume(ResumeAttempt {
            game_session_id: session,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[93; 16]).map_err(debug)?,
            last_applied_server_sequence: 0,
            supported_capabilities: &[],
        }),
    );
    tokio::pin!(resuming);
    tokio::select! {
        result = &mut resuming => return Err(format!("reconnect ended before native restore: {result:?}").into()),
        () = barrier.0.notified() => {}
    }
    assert_eq!(
        store.current_session_at(session).await?.0.session_state(),
        GameSessionState::Active
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .player_control_facts(actor, session)
            .map_err(debug)?
            .control_loss,
        Some(mark)
    );
    let facts = &owner.bundle_map().ok_or("Doomforge AI bundle")?.facts;
    let purple_fire = || purple_fire_count(facts);
    let raised_at = owner.owner_ms() * 1_000;
    {
        let mut runtime = owner.runtime.lock().await;
        raise_shield(&mut runtime, boss, raised_at, b"nrwicked-reconnect-shield")?;
    }
    assert_eq!(purple_fire(), 0);
    // Run both owner deadlines across the original grace boundary while the
    // committed resume is paused before its native restore.
    let before = super::HOST_NOW.replace(Some(mark.grace_deadline));
    let ai: TestResult = async {
        use super::srx3_native_source_cast_fixtures::settle_monster_melee_at;
        settle_monster_melee_at(owner, raised_at).await?;
        assert_eq!(purple_fire(), 0);
        settle_monster_melee_at(owner, raised_at + 1_500_000).await?;
        assert_eq!(
            purple_fire(),
            1,
            "the owner projects fire while restore is paused"
        );
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime
                .player_control_facts(actor, session)
                .map_err(debug)?
                .control_loss,
            Some(mark)
        );
        Ok(())
    }
    .await;
    super::HOST_NOW.set(before);
    barrier.1.notify_one();
    let resumed = resuming.await.map_err(debug)?;
    ai?;
    {
        let runtime = owner.runtime.lock().await;
        assert!(runtime.contains_live_creature(boss));
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            ARENA_ENTRY
        );
        assert_eq!(
            runtime
                .player_control_facts(actor, session)
                .map_err(debug)?
                .control_loss,
            None
        );
    }

    // Import an already-expired, unrecovered loss. The real session owner must
    // commit release and remove the exact participant before the AI retires the room.
    let deadline: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint-1")
            .fetch_one(&h.pool)
            .await?;
    let epoch = mark.epoch + 1;
    let lost = sqlx::query(
        "UPDATE game_durability_reconnect_sessions
            SET session_state=1,current_transport_ref=NULL,predecessor_generation=current_generation,
                control_loss_epoch=$2::text::numeric,original_grace_deadline=$3,attempt_count=0
          WHERE game_session_id=encode($1,'hex')::uuid AND session_state=2",
    ).bind(session.as_bytes().as_slice()).bind(epoch.to_string()).bind(deadline)
        .execute(&h.pool).await?;
    assert_eq!(lost.rows_affected(), 1);
    owner
        .runtime
        .lock()
        .await
        .record_control_loss(
            actor,
            session,
            ControlLossMark {
                epoch,
                grace_deadline: deadline,
            },
        )
        .map_err(debug)?;
    assert_eq!(
        owner.release_after_grace(resumed).await,
        GraceExpiryResult::Released
    );
    drive_encounter_ai_until(owner, async || {
        !owner.runtime.lock().await.contains_live_creature(boss)
    }).await?;
    assert_eq!(purple_fire(), 0, "the post-release AI phase tick cleared the fight");
    let runtime = owner.runtime.lock().await;
    assert!(!runtime.contains_live_creature(boss));
    assert!(!runtime.contains_live_creature(forgemaster));
    assert!(
        owner
            .states
            .spell_states
            .lock()
            .await
            .encounter_phases
            .active
            .lock()
            .map_err(|_| "phases")?
            .is_empty()
    );
    Ok(())
}

async fn drive_encounter_ai_until(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    phase_changed: impl AsyncFnMut() -> bool,
) -> TestResult {
    let room = owner.rooms().gate_monster_ai().ok_or("Doomforge AI gate")?;
    assert!(matches!(room.movement_cells().index(),
        crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)));
    let due = owner.states.spell_states.lock().await.next_monster_ai_pass_us;
    assert!(
        super::srx3_native_source_cast_fixtures::settle_monster_melee_at_until(
            owner, owner.owner_now().get().max(due), phase_changed,
        ).await?,
        "the qualified AI turn did not apply the expected encounter phase"
    );
    Ok(())
}
