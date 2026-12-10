use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id, join_two};
use super::house_transfer_fixtures::{RecoveryIdentifiers, RecoverySource};
use super::item_look_fixtures::{read_frame, seed_main_backpack};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, CharacterLease, MessageType, MovementLocalPosition, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, test_command};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    LivenessPolicy, admit_frame, serve_admitted,
};
use crate::gameplay_transport::item_view::SessionItemView;
use crate::gameplay_transport::world_map::{MapUpdate, SessionMapView};
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use crate::spell::cast::CharacterCastFacts;
use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::recovery::{ClientResumeValue, encode_client_resume};
use oteryn_protocol_oteryn::world_map::{
    MapOrigin, decode_world_map_delta, decode_world_map_snapshot,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_snapshot_chunk,
    encode_client_command,
};
use tokio::io::AsyncWriteExt;

use std::time::Duration;
use tokio::io::DuplexStream;

#[path = "client_e2e/c16a.rs"]
mod c16a;

const BARRIER_LIVENESS: LivenessPolicy = LivenessPolicy {
    interval: Duration::from_secs(600),
    missed_limit: 3,
};

#[test]
fn aimed_wall_and_growth_publish_their_variant_and_gate_the_step() -> TestResult {
    run_async(async |admin| {
        // Crystal 201189f8 data/scripts/runes/magic_wall.lua:15–20.
        // Crystal 201189f8 data/scripts/runes/wild_growth.lua:15–20 selects the
        // variants. Global's duration follows https://tibia.fandom.com/wiki/Wild_Growth_Rune.
        for (rune, output, blocking, lifetime) in [
            (3180, 2128, true, 16_000..=24_000),
            (3156, 2130, true, 30_000..=60_000),
            (3180, 10181, false, 16_000..=24_000),
            (3156, 10182, false, 30_000..=60_000),
        ] {
            tokio::time::timeout(
                Duration::from_secs(180),
                barrier_case(
                    admin.clone(),
                    rune,
                    Some((output, blocking, lifetime)),
                    BarrierCheck::Step,
                ),
            )
            .await??;
        }
        println!(
            "POSTGRES_CASE_COMPLETED aimed_wall_and_growth_publish_their_variant_and_gate_the_step"
        );
        Ok(())
    })
}

#[test]
fn wall_and_growth_refuse_occupied_blocked_off_floor_and_stale_targets_without_debit() -> TestResult
{
    run_async(async |admin| {
        for rune in [3180, 3156] {
            tokio::time::timeout(
                Duration::from_secs(180),
                barrier_case(admin.clone(), rune, None, BarrierCheck::Step),
            )
            .await??;
        }
        println!(
            "POSTGRES_CASE_COMPLETED wall_and_growth_refuse_occupied_blocked_off_floor_and_stale_targets_without_debit"
        );
        Ok(())
    })
}

#[test]
fn wall_and_growth_replay_lost_cast_and_step_results_once_across_generations() -> TestResult {
    run_async(async |admin| {
        for (rune, output, lifetime) in [
            (3180, 10181, 16_000..=24_000),
            (3156, 10182, 30_000..=60_000),
        ] {
            tokio::time::timeout(
                Duration::from_secs(180),
                barrier_case(
                    admin.clone(),
                    rune,
                    Some((output, false, lifetime)),
                    BarrierCheck::Replay,
                ),
            )
            .await??;
        }
        println!(
            "POSTGRES_CASE_COMPLETED wall_and_growth_replay_lost_cast_and_step_results_once_across_generations"
        );
        Ok(())
    })
}

#[test]
fn wall_and_growth_keep_occupied_fire_then_replace_it_before_minting() -> TestResult {
    run_async(async |admin| {
        // Crystal 201189f8 src/creatures/combat/spells.cpp:607 checks an occupied
        // tile before dispatching the placement callback.
        for (rune, output, lifetime) in [
            (3180, 10181, 16_000..=24_000),
            (3156, 10182, 30_000..=60_000),
        ] {
            tokio::time::timeout(
                Duration::from_secs(180),
                barrier_case(
                    admin.clone(),
                    rune,
                    Some((output, false, lifetime)),
                    BarrierCheck::Replace,
                ),
            )
            .await??;
        }
        println!(
            "POSTGRES_CASE_COMPLETED wall_and_growth_keep_occupied_fire_then_replace_it_before_minting"
        );
        Ok(())
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BarrierCheck {
    Client,
    Step,
    Replay,
    Replace,
}

async fn barrier_case(
    admin: String,
    rune: u32,
    placement: Option<(u32, bool, std::ops::RangeInclusive<i64>)>,
    check: BarrierCheck,
) -> TestResult {
    let blocking = placement.as_ref().is_none_or(|(_, blocking, _)| *blocking);
    let harness = Harness::create_with_admission_seed(admin, "c16a_barrier", true, false).await?;
    prepare_current_session(&harness).await?;
    let recovery_source = if check == BarrierCheck::Replay {
        Some(RecoverySource::start(&harness).await?)
    } else {
        None
    };
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let entry_room = pin.qualified_room();
    let (map, x, y) = if placement.is_some() {
        (
            crate::map::spell_tiles::tests::movement_arena::world(),
            100,
            100,
        )
    } else {
        // The existing bundle has a projectile-blocking wall at (4, 0)
        // and valid ground on the far side at (6, 0).
        (crate::map::spell_tiles::tests::world(), 1, 0)
    };
    let cells = map
        .movement_cells(entry_room.movement_cells())
        .map_err(debug)?;
    // Runtime floors are the negation of the bundle's native floors.
    let start = MovementLocalPosition { x, y, floor: 7 };
    let room = entry_room
        .bundle_view(
            cells.clone(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("bundle field room")?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let dependencies =
        Dependencies::with_content(channel_pin, entry_room.clone(), native.spell_book().clone())?;
    let (actor, session) = (dependencies.actor, dependencies.admitted.game_session_id);
    {
        let mut runtime = dependencies.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
    }
    let mut owner = dependencies.owner(&harness, &authority);
    if let Some(source) = &recovery_source {
        owner.evidence = &source.evidence;
    }
    let _simulation_clock = owner.freeze_owner_clock_for_test();
    owner.active_generation = Some(active);
    owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(None, Some(&room));
    owner.movement_cells = (&cells).into();
    // Client intents use the same sealed wire frame as the published map;
    // runtime positions above remain physical +z, while Bundle wire uses -z.
    let wire_frame = {
        let runtime = owner.runtime.lock().await;
        owner
            .wire_position_frame(&runtime)
            .ok_or("field wire frame")?
    };
    let wire_start = wire_frame.project(start).ok_or("project field caster")?;
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[11, 30],
        crate::foundation::RuntimeScopeRefV1::channel(world, dependencies.admitted.channel_id),
        1,
        "policy-1",
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
    )
    .map_err(debug)?;
    let formula = native.training_formula().ok_or("training formula")?;
    let druid = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
    harness
        .root
        .commit_character_build(
            &authority,
            &harness.node,
            setup_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: druid.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    // Use the real build writer and reload its durable magic level before USE.
    let trained =
        DurableBuildState::new(druid.vocation(), (10, 0), druid.skills()).map_err(debug)?;
    harness
        .root
        .commit_character_build(
            &authority,
            &harness.node,
            setup_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(91)).map_err(debug)?,
                cause: BuildCause::Training,
                before: druid,
                after: trained.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    {
        let runtime = dependencies.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    CharacterCastFacts {
                        level: 50,
                        magic_level: 10,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &trained));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&trained, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    let key = format!("oteryn:item.tibia.i{rune}");
    const FIRE_RUNE: &str = "oteryn:item.tibia.i3188";
    let inventory = [(key.as_str(), 3), (FIRE_RUNE, 3)];
    let count = 1 + usize::from(check == BarrierCheck::Replace);
    seed_main_backpack(&harness, &inventory[..count]).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice()).bind(room.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
        .bind(id(42).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,$3,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'field-runes-fixture')")
        .bind(id(42).as_slice()).bind(if blocking { 2_i16 } else { 1_i16 })
        .bind(20_i32).execute(&harness.pool).await?;
    let mut admitted = dependencies.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    admitted.item_fence = item_fence_of(current);
    admitted.continuity.selected_capabilities = owner
        .required_capabilities
        .authenticate_support(&[4, 6, 11, 15, 18, 22, 30, 91])
        .map_err(debug)?
        .selected();

    let index = native.item_index().ok_or("inventory index")?;
    let rune_definition = index
        .definition_ref("Item", &key, index.revision(&key).ok_or("rune revision")?)
        .ok_or("rune definition")?;
    if check == BarrierCheck::Client {
        let (output, _, _) = placement.ok_or("client barrier placement")?;
        c16a::exercise(&owner, admitted, rune_definition, output, start).await?;
        let durable: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1),
                    (SELECT quantity FROM game_item_instances WHERE definition_production_key=$2)",
        )
        .bind(format!("oteryn:item.tibia.i{output}"))
        .bind(&key)
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(durable, (1, 2));
        drop(owner);
        drop(authority);
        drop(seal);
        return harness.cleanup().await;
    }
    let fire_definition = index
        .revision(FIRE_RUNE)
        .and_then(|revision| index.definition_ref("Item", FIRE_RUNE, revision));
    let mut map_view = SessionMapView::default();
    let mut map_items = SessionItemView::resume(admitted.continuity.item_view).with_map_view();
    let Some(MapUpdate::Snapshot(snapshot)) = owner
        .observe_world_map(actor, &mut map_view, &mut map_items)
        .await
        .ok_or("map baseline")?
        .map_err(debug)?
    else {
        return Err("map baseline must be a snapshot".into());
    };
    let base_map = decode_world_map_snapshot(&snapshot.payload).map_err(debug)?;
    let map_header = base_map.header;
    let (server, client) = tokio::io::duplex(1 << 20);
    let serving = serve_until_disconnect(server, admitted, &owner);
    let casting = async {
        let mut client = client;
        let mut handle = None;
        let mut fire_handle = None;
        let last_applied = loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            decode_character_inventory(domain.payload).map_err(debug)?;
                        handle = inventory
                            .entries
                            .iter()
                            .find(|item| item.item_definition_ref == rune_definition)
                            .map(|item| item.handle);
                        fire_handle = inventory
                            .entries
                            .iter()
                            .find(|item| Some(item.item_definition_ref) == fire_definition)
                            .map(|item| item.handle);
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break envelope.server_sequence();
            }
        };
        let handle = handle.ok_or("rune handle")?;
        let Some((output, blocking, lifetime)) = placement else {
            use std::num::NonZeroU64;
            let stale = NonZeroU64::new(handle.get() + 1_000).ok_or("stale rune handle")?;
            let command = admitted.continuity.next_command_id;
            for (offset, (name, carried, x, floor, expected)) in [
                (
                    "occupied",
                    handle,
                    start.x,
                    wire_start.floor,
                    UseDisposition::TargetIllegal,
                ),
                (
                    "blocked sight",
                    handle,
                    6,
                    wire_start.floor,
                    UseDisposition::TargetIllegal,
                ),
                (
                    "other floor",
                    handle,
                    start.x,
                    wire_start.floor + 1,
                    UseDisposition::TargetIllegal,
                ),
                (
                    "stale handle",
                    stale,
                    start.x,
                    wire_start.floor,
                    UseDisposition::StaleState,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let intent = UseIntent {
                    target: UseTarget::Item(carried),
                    use_with: None,
                    use_with_map_item: None,
                    use_with_position: Some(SpellTargetPosition {
                        x,
                        y: wire_start.y,
                        floor,
                    }),
                };
                let result = send(
                    &mut client,
                    command + u64::try_from(offset)?,
                    COMMAND_TYPE_USE_INTENT,
                    &encode_item_use_intent(&intent).map_err(debug)?,
                )
                .await?;
                assert_eq!(
                    decode_use_result(&result).map_err(debug)?,
                    expected,
                    "rune {rune}: {name}"
                );
                if name == "blocked sight" {
                    eprintln!("C16A_REFUSAL_CAPTURE {rune} {result:02x?}");
                }
                let (ground, receipts, quantity): (i64, i64, i64) = sqlx::query_as(
                    "SELECT (SELECT count(*) FROM game_item_ground_locations),
                            (SELECT count(*) FROM game_spell_item_receipts),
                            (SELECT quantity FROM game_item_instances WHERE definition_production_key=$1)",
                ).bind(&key).fetch_one(&harness.pool).await?;
                assert_eq!(
                    (ground, receipts, quantity),
                    (0, 0, 3),
                    "rune {rune}: {name}"
                );
            }
            return Ok(None);
        };
        let position = SpellTargetPosition {
            x: wire_start.x + 1,
            y: wire_start.y,
            floor: wire_start.floor,
        };
        let intent = UseIntent {
            target: UseTarget::Item(handle),
            use_with: None,
            use_with_map_item: None,
            use_with_position: Some(position),
        };
        let command = admitted.continuity.next_command_id;
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        if check == BarrierCheck::Replace {
            verify_field_replacement_precedence(
                &owner,
                &harness,
                &mut client,
                command,
                &intent,
                fire_handle.ok_or("Fire Field rune handle")?,
                output,
            )
            .await?;
            return Ok(None);
        }
        if check == BarrierCheck::Replay {
            write_command(
                &mut client,
                admitted.continuity.connection_generation,
                command,
                COMMAND_TYPE_USE_INTENT,
                &payload,
            )
            .await?;
            // Discard the committed reply at the old transport. The replacement
            // client reports only the snapshot cursor it actually applied.
            let (_, status, _) = read_result(&mut client, command).await?;
            assert_eq!(status, CommandStatus::Accepted);
            return Ok(Some((payload, last_applied, output)));
        }
        let result = send(&mut client, command, COMMAND_TYPE_USE_INTENT, &payload).await?;
        assert_eq!(
            decode_use_result(&result).map_err(debug)?,
            UseDisposition::Committed
        );
        let delta = read_tile_delta(&mut client, &map_header, start).await?;
        let tile = delta
            .tiles
            .iter()
            .find(|tile| {
                (tile.position.x, tile.position.y, tile.position.floor)
                    == (start.x + 1, start.y, start.floor)
            })
            .ok_or("barrier tile in the map delta")?;
        assert_eq!(tile.items.len(), 2);
        assert_eq!(u32::from(tile.items[1].appearance_id), output);
        assert_eq!(tile.items[1].count, 1);
        assert!(matches!(tile.items[1].origin, MapOrigin::Handle(_)));
        if blocking {
            use oteryn_protocol_oteryn::world_map::{
                WorldMapViewDelta, WorldMapViewSnapshot, encode_world_map_delta,
                encode_world_map_snapshot,
            };
            let base_tiles: Vec<_> = base_map
                .tiles
                .iter()
                .filter(|entry| {
                    entry.position.y == start.y
                        && entry.position.floor == start.floor
                        && [start.x, start.x + 1].contains(&entry.position.x)
                })
                .cloned()
                .collect();
            let capture_snapshot = encode_world_map_snapshot(&WorldMapViewSnapshot {
                header: map_header,
                tiles: base_tiles.clone(),
            })
            .map_err(debug)?;
            let capture_place = encode_world_map_delta(
                &map_header,
                &WorldMapViewDelta {
                    header: delta.header,
                    tiles: vec![tile.clone()],
                    cleared: vec![],
                },
            )
            .map_err(debug)?;
            eprintln!("C16A_CAPTURE {output} {capture_snapshot:02x?} {capture_place:02x?}");
        }
        let (instance, item, spatial_position, occurred, deadline): (String, String, Vec<u8>, i64, i64) = sqlx::query_as(
            "SELECT i.item_instance_id::text, i.definition_production_key, g.spatial_position, r.occurred_at_unix_ms, l.expires_at_unix_ms
             FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id)
             JOIN game_spell_item_lines l USING(item_instance_id)
             JOIN game_spell_item_receipts r USING(transaction_id) WHERE l.operation_kind=1",
        ).fetch_one(&harness.pool).await?;
        assert_eq!(item, format!("oteryn:item.tibia.i{output}"));
        let mut expected_position = (start.x + 1).to_be_bytes().to_vec();
        expected_position.extend_from_slice(&start.y.to_be_bytes());
        expected_position.extend_from_slice(&start.floor.to_be_bytes());
        assert_eq!(spatial_position, expected_position);
        let duration = deadline - occurred;
        assert!(
            lifetime.contains(&duration),
            "{item} persisted for {duration} ms"
        );
        assert_eq!(duration % 1_000, 0);
        let flags: (bool, bool, bool) = sqlx::query_as(
            "SELECT blocks_movement, blocks_projectile, immovable_block_solid
             FROM game_spell_item_lines WHERE item_instance_id=$1::uuid AND operation_kind=1",
        )
        .bind(&instance)
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(flags, (blocking, rune == 3180, blocking));
        let result = send(
            &mut client,
            command + 1,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            &encode_step_intent(StepDirection::East),
        )
        .await?;
        assert_eq!(
            decode_step_result(&result).map_err(debug)?,
            if blocking {
                StepDisposition::Blocked
            } else {
                StepDisposition::Moved
            }
        );
        let after = owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        assert_eq!(after.x, start.x + i32::from(!blocking));
        assert_eq!((after.y, after.floor), (start.y, start.floor));
        let still_ground: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_item_ground_locations WHERE item_instance_id=$1::uuid)")
            .bind(&instance).fetch_one(&harness.pool).await?;
        assert_eq!(still_ground, blocking);
        let removals: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_field_removals WHERE item_instance_id=$1::uuid",
        )
        .bind(&instance)
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(removals, i64::from(!blocking));

        if blocking {
            // Keep the authored database deadline. Wait for that exact stored
            // timestamp using the same PostgreSQL millisecond clock as the owner.
            loop {
                let due: bool = sqlx::query_scalar(
                    "SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint >= $1",
                )
                .bind(deadline)
                .fetch_one(&harness.pool)
                .await?;
                if due {
                    break;
                }
                tokio::task::yield_now().await;
            }
        }
        owner
            .states
            .spell_states
            .lock()
            .await
            .next_item_deadline_pass_us = 0;
        owner.drain_source_item_deadlines().await;
        let (ground, expiry): (bool, Option<i64>) = sqlx::query_as(
            "SELECT EXISTS(SELECT 1 FROM game_item_ground_locations WHERE item_instance_id=$1::uuid),
                    (SELECT expires_at_unix_ms FROM game_spell_item_expiry_receipts WHERE item_instance_id=$1::uuid)",
        ).bind(&instance).fetch_one(&harness.pool).await?;
        assert!(!ground);
        // A safe barrier removed by the step owns the only terminal receipt.
        assert_eq!(expiry, blocking.then_some(deadline));

        if blocking {
            let removed = read_tile_delta(&mut client, &map_header, start).await?;
            let tile = removed
                .tiles
                .iter()
                .find(|tile| {
                    (tile.position.x, tile.position.y, tile.position.floor)
                        == (start.x + 1, start.y, start.floor)
                })
                .ok_or("expiry map tile")?;
            assert_eq!(tile.items.len(), 1);
            let capture =
                oteryn_protocol_oteryn::world_map::encode_world_map_delta(&map_header, &removed)
                    .map_err(debug)?;
            eprintln!("C16A_REMOVAL_CAPTURE {output} {capture:02x?}");

            let result = send(
                &mut client,
                command + 2,
                COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                &encode_step_intent(StepDirection::East),
            )
            .await?;
            assert_eq!(
                decode_step_result(&result).map_err(debug)?,
                StepDisposition::Moved
            );
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position()
                    .x,
                start.x + 1,
            );
        }
        let quantity: i64 = sqlx::query_scalar(
            "SELECT quantity FROM game_item_instances WHERE definition_production_key=$1",
        )
        .bind(&key)
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(quantity, 2);
        Ok::<_, Box<dyn std::error::Error>>(None)
    };
    let (served, cast) = join_two(serving, casting).await;
    let cast = cast?;
    let lost = served?;
    if let Some((payload, last_applied, output)) = cast {
        verify_barrier_recovery(&owner, &harness, lost, &payload, last_applied, &key, output)
            .await?;
    }
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}

async fn read_tile_delta(
    client: &mut DuplexStream,
    header: &oteryn_protocol_oteryn::world_map::MapViewHeader,
    start: MovementLocalPosition,
) -> TestResult<oteryn_protocol_oteryn::world_map::WorldMapViewDelta> {
    use oteryn_protocol_oteryn::{decode_state_delta, world_map::STATE_DOMAIN_WORLD_MAP_VIEW};
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
        if envelope.message_type() != MessageType::StateDelta {
            continue;
        }
        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
        if delta.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW {
            let delta = decode_world_map_delta(header, delta.payload).map_err(debug)?;
            if delta.tiles.iter().any(|tile| {
                (tile.position.x, tile.position.y, tile.position.floor)
                    == (start.x + 1, start.y, start.floor)
            }) {
                return Ok(delta);
            }
        }
    }
}

async fn send(
    client: &mut DuplexStream,
    command: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let frame = test_command(command, kind, payload);
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command);
            return Ok(result.payload.to_vec());
        }
    }
}

async fn setup_fence(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
) -> TestResult<crate::durability::character_progression::CurrentCharacterGameplayFence> {
    // The two independent reads share the root's bounded holder with its
    // asynchronous pool cleanup. A retry obtains a completely fresh fence;
    // an unavailable read never substitutes persisted setup evidence.
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            if let Ok(fence) = current_fence(owner, session).await {
                return fence;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(debug)
}

async fn resume_and_replay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    last_applied: u64,
    kind: u32,
    payload: &[u8],
    nonce: u8,
) -> TestResult<(AdmittedSession, DuplexStream, DuplexStream)> {
    assert_eq!(
        owner.lose_control(lost, Duration::ZERO, None).await,
        ControlLossResult::Recorded,
    );
    let token = RecoverySource::token(nonce)?;
    let frame = encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: token.as_bytes(),
        last_applied_server_sequence: last_applied,
        schema_revision: 1,
        client_build_id: "barrier-recovery",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let resumed = admit_frame(&mut server, &frame, owner, &RecoveryIdentifiers(nonce))
        .await
        .map_err(debug)?;
    let frame = read_frame(&mut client).await?;
    assert_eq!(
        decode_wire_envelope(&frame).map_err(debug)?.message_type(),
        MessageType::ServerResumeAccepted,
    );
    assert_eq!(resumed.game_session_id, lost.game_session_id);
    assert_eq!(resumed.runtime_actor, lost.runtime_actor);
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1,
    );
    assert_eq!(
        resumed.continuity.next_command_id,
        lost.continuity.next_command_id,
    );
    write_command(
        &mut client,
        resumed.continuity.connection_generation,
        resumed.continuity.next_command_id - 1,
        kind,
        payload,
    )
    .await?;
    Ok((resumed, server, client))
}

async fn write_command(
    client: &mut DuplexStream,
    generation: u64,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult {
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    Ok(())
}

async fn read_result(
    client: &mut DuplexStream,
    command: u64,
) -> TestResult<(u64, CommandStatus, Vec<u8>)> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command);
            return Ok((
                envelope.server_sequence(),
                result.status,
                result.payload.to_vec(),
            ));
        }
    }
}

async fn serve_until_disconnect(
    mut server: DuplexStream,
    admitted: AdmittedSession,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<AdmittedSession> {
    match serve_admitted(&mut server, admitted, owner, BARRIER_LIVENESS).await {
        ConnectionEnd::AdmittedThenDisconnected(session) => Ok(session),
        other => Err(format!("unexpected barrier connection end: {other:?}").into()),
    }
}

async fn stale_barrier_commands_cannot_change_the_tile(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    cast: &[u8],
    step: &[u8],
) -> TestResult {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let mut stale_cast = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
        lost.continuity.selected_capabilities.as_slice(),
        cast,
    )
    .map_err(debug)?;
    stale_cast
        .use_with_position
        .as_mut()
        .ok_or("stale cast aim")?
        .x += 2;
    let stale_cast = encode_item_use_intent(&stale_cast).map_err(debug)?;
    // Both commands would otherwise have legal targets: a vacant aim tile and
    // the adjacent safe barrier. The old cast is past its attack cooldown.
    owner.states.test_owner_time.store(
        owner.owner_now().get() + 3_000_001,
        std::sync::atomic::Ordering::Relaxed,
    );
    for (offset, kind, payload) in [
        (0, COMMAND_TYPE_USE_INTENT, stale_cast.as_slice()),
        (1, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, step),
    ] {
        write_command(
            &mut client,
            lost.continuity.connection_generation,
            lost.continuity.next_command_id + offset,
            kind,
            payload,
        )
        .await?;
    }
    client.shutdown().await?;
    let end = serve_admitted(&mut server, lost, owner, BARRIER_LIVENESS).await;
    drop(server);
    assert!(
        matches!(
            end,
            ConnectionEnd::AdmittedThenDisconnected(_)
                | ConnectionEnd::AdmittedThenControlLost(_)
                | ConnectionEnd::AdmittedThenClosed(_, _),
        ),
        "{end:?}"
    );
    loop {
        match read_frame(&mut client).await {
            Ok(frame) => assert_ne!(
                decode_wire_envelope(&frame).map_err(debug)?.message_type(),
                MessageType::CommandResult,
            ),
            Err(error) => {
                assert_eq!(
                    error
                        .downcast_ref::<std::io::Error>()
                        .map(std::io::Error::kind),
                    Some(std::io::ErrorKind::UnexpectedEof),
                );
                break;
            }
        }
    }
    Ok(())
}

async fn verify_barrier_recovery(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    lost_cast: AdmittedSession,
    cast: &[u8],
    last_applied: u64,
    key: &str,
    output: u32,
) -> TestResult {
    let actor = lost_cast.runtime_actor.ok_or("barrier caster")?;
    let start = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    let cast_id = lost_cast.continuity.next_command_id - 1;
    let step = encode_step_intent(StepDirection::East);
    let (resumed, server, client) = resume_and_replay(
        owner,
        lost_cast,
        last_applied,
        COMMAND_TYPE_USE_INTENT,
        cast,
        81,
    )
    .await?;
    assert_barrier_recovery_counts(harness, key, output, (1, 0, 1, 2)).await?;
    stale_barrier_commands_cannot_change_the_tile(owner, lost_cast, cast, &step).await?;
    assert_barrier_recovery_counts(harness, key, output, (1, 0, 1, 2)).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        start
    );

    let driving = async {
        let mut client = client;
        let (last_applied, status, payload) = read_result(&mut client, cast_id).await?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        assert_eq!(
            decode_use_result(&payload).map_err(debug)?,
            UseDisposition::Committed
        );
        write_command(
            &mut client,
            resumed.continuity.connection_generation,
            cast_id + 1,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            &step,
        )
        .await?;
        let (_, status, _) = read_result(&mut client, cast_id + 1).await?;
        assert_eq!(status, CommandStatus::Accepted);
        // The proxy drains the frame and closes this transport. Its sequence is
        // intentionally absent from the replacement client's applied cursor.
        Ok::<_, Box<dyn std::error::Error>>(last_applied)
    };
    let (served, driven) = join_two(serve_until_disconnect(server, resumed, owner), driving).await;
    let last_applied = driven?;
    let lost_step = served?;
    assert_barrier_recovery_counts(harness, key, output, (1, 1, 0, 2)).await?;

    let (resumed, server, client) = resume_and_replay(
        owner,
        lost_step,
        last_applied,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &step,
        82,
    )
    .await?;
    let driving = async {
        let mut client = client;
        let (_, status, payload) = read_result(&mut client, cast_id + 1).await?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        assert_eq!(
            decode_step_result(&payload).map_err(debug)?,
            StepDisposition::Moved
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (served, driven) = join_two(serve_until_disconnect(server, resumed, owner), driving).await;
    driven?;
    served?;
    assert_barrier_recovery_counts(harness, key, output, (1, 1, 0, 2)).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        MovementLocalPosition {
            x: start.x + 1,
            ..start
        },
    );
    Ok(())
}

async fn assert_barrier_recovery_counts(
    harness: &Harness,
    key: &str,
    output: u32,
    expected: (i64, i64, i64, i64),
) -> TestResult {
    let actual: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_spell_item_receipts),
                (SELECT count(*) FROM game_field_removals),
                (SELECT count(*) FROM game_item_ground_locations g
                 JOIN game_item_instances i USING(item_instance_id)
                 WHERE i.definition_production_key=$2),
                (SELECT quantity FROM game_item_instances WHERE definition_production_key=$1)",
    )
    .bind(key)
    .bind(format!("oteryn:item.tibia.i{output}"))
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(
        actual, expected,
        "rune {key}: receipts, removals, live barriers, charges"
    );
    Ok(())
}

async fn verify_field_replacement_precedence(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    client: &mut DuplexStream,
    command: u64,
    barrier: &UseIntent,
    fire_handle: std::num::NonZeroU64,
    output: u32,
) -> TestResult {
    let fire = UseIntent {
        target: UseTarget::Item(fire_handle),
        ..barrier.clone()
    };
    let result = send(
        client,
        command,
        COMMAND_TYPE_USE_INTENT,
        &encode_item_use_intent(&fire).map_err(debug)?,
    )
    .await?;
    assert_eq!(
        decode_use_result(&result).map_err(debug)?,
        UseDisposition::Committed
    );
    let field: (String, String) = sqlx::query_as(
        "SELECT item_instance_id::text, definition_production_key
         FROM game_item_ground_locations JOIN game_item_instances USING(item_instance_id)",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(field.1, "oteryn:item.tibia.i21465");

    let result = send(
        client,
        command + 1,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &encode_step_intent(StepDirection::East),
    )
    .await?;
    assert_eq!(
        decode_step_result(&result).map_err(debug)?,
        StepDisposition::Moved
    );
    owner.states.test_owner_time.store(
        owner.owner_now().get() + 3_000_001,
        std::sync::atomic::Ordering::Relaxed,
    );
    let cast = encode_item_use_intent(barrier).map_err(debug)?;
    let result = send(client, command + 2, COMMAND_TYPE_USE_INTENT, &cast).await?;
    assert_eq!(
        decode_use_result(&result).map_err(debug)?,
        UseDisposition::TargetIllegal
    );
    let still_ground: Vec<String> =
        sqlx::query_scalar("SELECT item_instance_id::text FROM game_item_ground_locations LIMIT 2")
            .fetch_all(&harness.pool)
            .await?;
    assert_eq!(still_ground, [field.0.as_str()]);
    let occupied_receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_spell_item_receipts WHERE command_id=$1::text::numeric",
    )
    .bind((command + 2).to_string())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(occupied_receipts, 0);

    let result = send(
        client,
        command + 3,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        &encode_step_intent(StepDirection::West),
    )
    .await?;
    assert_eq!(
        decode_step_result(&result).map_err(debug)?,
        StepDisposition::Moved
    );
    let result = send(client, command + 4, COMMAND_TYPE_USE_INTENT, &cast).await?;
    assert_eq!(
        decode_use_result(&result).map_err(debug)?,
        UseDisposition::Committed
    );
    let replacement: (String, String) = sqlx::query_as(
        "SELECT item_instance_id::text, definition_production_key
         FROM game_item_ground_locations JOIN game_item_instances USING(item_instance_id)",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(replacement.1, format!("oteryn:item.tibia.i{output}"));
    let operations: Vec<(i16, String, i64, i64)> = sqlx::query_as(
        "SELECT l.operation_kind,l.item_instance_id::text,l.quantity_before,l.quantity_after
         FROM game_spell_item_lines l JOIN game_spell_item_receipts r USING(transaction_id)
         WHERE r.command_id=$1::text::numeric ORDER BY l.ordinal LIMIT 4",
    )
    .bind((command + 4).to_string())
    .fetch_all(&harness.pool)
    .await?;
    assert_eq!(
        operations,
        [
            (2, field.0, 1, 0),
            (1, replacement.0, 0, 1),
            (5, crate::gameplay_transport::canonical_uuid(&id(71)), 3, 2),
        ]
    );
    Ok(())
}
