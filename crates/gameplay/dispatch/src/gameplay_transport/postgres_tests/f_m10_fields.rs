//! M10 wall and safe-field refusals through USE and STEP on the same connection.
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::e2e_mkt_rows::record_activation;
use super::fixture::{Harness, debug, id, run};
use super::item_look_fixtures::{read_frame, seed_main_backpack};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, MessageType, MovementLocalPosition, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, test_command};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::item_fence_of;
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use crate::spell::cast::CharacterCastFacts;
use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};
use oteryn_protocol_oteryn::{decode_command_result, decode_snapshot_chunk};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[derive(Clone, Copy)]
enum Field {
    MagicWall,
    SafeFire,
}

#[test]
fn m10_fields_blocked_magic_wall_keeps_position_hp_and_rune_quantity() -> TestResult {
    on_thread(
        Field::MagicWall,
        "m10_fields_blocked_magic_wall_keeps_position_hp_and_rune_quantity",
    )
}

#[test]
fn m10_fields_safe_fire_allows_entry_without_a_condition_or_extra_charge() -> TestResult {
    on_thread(
        Field::SafeFire,
        "m10_fields_safe_fire_allows_entry_without_a_condition_or_extra_charge",
    )
}

fn on_thread(field: Field, name: &str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| scenario(admin, field).await).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "M10 field PostgreSQL thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(admin: String, field: Field) -> TestResult {
    // Crystal 201189f8 data/scripts/runes/magic_wall.lua:15-21,40-44 and
    // src/creatures/combat/combat.cpp:1199-1211,2638-2660 define the wall and safe fire.
    let (tag, rune, product, world_type, step_disposition) = match field {
        Field::MagicWall => (
            "m10_magic_wall",
            3180,
            "oteryn:item.tibia.i2128",
            2_i16,
            StepDisposition::Blocked,
        ),
        Field::SafeFire => (
            "m10_safe_fire",
            3188,
            "oteryn:item.tibia.i21465",
            1_i16,
            StepDisposition::Moved,
        ),
    };
    let harness = Harness::create_with_admission_seed(admin, tag, true, false).await?;
    prepare_current_session(&harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = Dependencies::new()?.admitted.world_id;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active field content")?;
    let native = active.native_gameplay().ok_or("native field content")?;
    let map = crate::map::spell_tiles::tests::movement_arena::world();
    let room = pin.qualified_room();
    let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
    let start = MovementLocalPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        map.frame_binding_digest(world),
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    record_activation(&harness, &channel_pin).await?;
    let mut deps =
        Dependencies::with_content(channel_pin, room.clone(), native.spell_book().clone())?;
    deps.combat_room = Some(
        room.bundle_view(
            cells.clone(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("qualified field room")?,
    );
    let mut owner = deps.owner(&harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[11, 30],
        crate::foundation::RuntimeScopeRefV1::channel(world, deps.admitted.channel_id),
        1,
        "policy-1",
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
    )
    .map_err(debug)?;
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = item_fence_of(current);
    admitted.continuity.selected_capabilities = owner
        .required_capabilities
        .authenticate_support(&[4, 6, 11, 15, 18, 22, 30, 91])
        .map_err(debug)?
        .selected();
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    let initial_build = DurableBuildState::default();
    let formula = native.training_formula().ok_or("training formula")?;
    let druid = convert_vocation(formula, &initial_build, "druid").map_err(debug)?;
    let trained =
        DurableBuildState::new(druid.vocation(), (10, 0), druid.skills()).map_err(debug)?;
    for (ordinal, cause, before, after) in [
        (90, BuildCause::VocationChoice, initial_build, druid.clone()),
        (91, BuildCause::Training, druid, trained.clone()),
    ] {
        harness
            .root
            .commit_character_build(
                &authority,
                &harness.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(ordinal)).map_err(debug)?,
                    cause,
                    before,
                    after,
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
    }
    {
        let runtime = owner.runtime.lock().await;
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
    let rune_key = format!("oteryn:item.tibia.i{rune}");
    let inventory_index = native.item_index().ok_or("inventory index")?;
    let rune_ref = inventory_index
        .definition_ref("Item", &rune_key, "definition-r1")
        .ok_or("rune profile")?;
    seed_main_backpack(&harness, &[(&rune_key, 3)]).await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id, revision) VALUES(encode($1,'hex')::uuid, 1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user, encode($1,'hex')::uuid, 'policy-1')")
        .bind(id(42).as_slice()).execute(&harness.pool).await?;
    sqlx::query(
        "INSERT INTO game_spell_field_world_policies          (world_id, world_policy_revision, world_type, protection_level, in_fight_ms, source_pin, control_role, decision_identity)          VALUES(encode($1,'hex')::uuid, 'policy-1', $2, 20, 60000,          '99902524e052f37574194466c2949c576e4ab269', session_user, 'm10-field-step')",
    ).bind(id(42).as_slice()).bind(world_type).execute(&harness.pool).await?;
    let wire_floor = {
        let runtime = owner.runtime.lock().await;
        owner
            .wire_position_frame(&runtime)
            .ok_or("field wire frame")?
            .project(start)
            .ok_or("wire position")?
            .floor
    };
    let rune_quantity = async || -> TestResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT COALESCE(sum(quantity), 0)::bigint FROM game_item_instances              WHERE definition_production_key=$1 AND lifecycle=1",
        ).bind(&rune_key).fetch_one(&harness.pool).await?)
    };
    let placed_fields = async || -> TestResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM game_item_ground_locations              JOIN game_item_instances USING(item_instance_id) WHERE definition_production_key=$1",
        ).bind(product).fetch_one(&harness.pool).await?)
    };
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
        drop(server);
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
    };
    let driving = async {
        let mut handle = None;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        handle = decode_character_inventory(domain.payload)
                            .map_err(debug)?
                            .entries
                            .iter()
                            .find(|row| row.item_definition_ref == rune_ref)
                            .map(|row| row.handle);
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        assert_eq!(rune_quantity().await?, 3);
        let target = SpellTargetPosition {
            x: start.x + 1,
            y: start.y,
            floor: wire_floor,
        };
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(handle.ok_or("rune handle")?),
            use_with: None,
            use_with_map_item: None,
            use_with_position: Some(target),
        })
        .map_err(debug)?;
        let cast = command(&mut client, 1, COMMAND_TYPE_USE_INTENT, &payload).await?;
        assert_eq!(
            decode_use_result(&cast).map_err(debug)?,
            UseDisposition::Committed
        );
        assert_eq!(rune_quantity().await?, 2);
        assert_eq!(placed_fields().await?, 1);
        let before = {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            states
                .get(&runtime, actor, session)
                .ok_or("field caster")?
                .vitals()
        };
        let step = command(
            &mut client,
            2,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            &encode_step_intent(StepDirection::East),
        )
        .await?;
        assert_eq!(decode_step_result(&step).map_err(debug)?, step_disposition);
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states
                .get(&runtime, actor, session)
                .ok_or("post-step caster")?;
            let expected = if matches!(field, Field::MagicWall) {
                start
            } else {
                MovementLocalPosition {
                    x: start.x + 1,
                    ..start
                }
            };
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                expected
            );
            assert_eq!(state.vitals().health, before.health);
            assert_eq!(state.vitals().mana, before.mana);
            assert!(
                !state
                    .owned_conditions()
                    .instances()
                    .iter()
                    .any(|condition| condition.provenance().lineage.is_some())
            );
        }
        assert_eq!(rune_quantity().await?, 2);
        assert_eq!(placed_fields().await?, 1);
        drop(client);
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let ((), driven) = tokio::time::timeout(Duration::from_secs(25), async {
        tokio::join!(serving, driving)
    })
    .await?;
    driven?;
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}

async fn command(
    client: &mut DuplexStream,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let frame = test_command(id, kind, payload);
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(envelope.message_type(), MessageType::ProtocolError);
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            return Ok(result.payload.to_vec());
        }
    }
}
