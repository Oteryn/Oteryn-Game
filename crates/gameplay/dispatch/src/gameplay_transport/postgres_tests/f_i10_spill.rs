use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition, NodeId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::map::boot::{BootPins, boot, tests::bundle_with_item_ids};
use crate::map::facts::ItemDefinition;
use crate::map::overlay::{TilePos, map_revision};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SpillCase {
    Filled,
    DonorDecay,
    TooFar,
    Empty,
    LostAck,
}

#[test]
fn ground_pour_empties_one_vial_and_creates_a_timed_splash() -> TestResult {
    run_case(
        SpillCase::Filled,
        "ground_pour_empties_one_vial_and_creates_a_timed_splash",
    )
}

#[test]
fn ground_splash_keeps_its_subtype_through_each_crystal_decay_stage() -> TestResult {
    run_case(
        SpillCase::DonorDecay,
        "ground_splash_keeps_its_subtype_through_each_crystal_decay_stage",
    )
}

#[test]
fn unreachable_ground_pour_preserves_the_filled_vial() -> TestResult {
    run_case(
        SpillCase::TooFar,
        "unreachable_ground_pour_preserves_the_filled_vial",
    )
}

#[test]
fn two_empty_vessels_refuse_a_pour_without_mutating_either() -> TestResult {
    run_case(
        SpillCase::Empty,
        "two_empty_vessels_refuse_a_pour_without_mutating_either",
    )
}

#[test]
fn spill_reply_lost_before_resume_replays_one_durable_splash() -> TestResult {
    run_case(
        SpillCase::LostAck,
        "spill_reply_lost_before_resume_replays_one_durable_splash",
    )
}

fn run_case(case: SpillCase, name: &'static str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "f_i10_spill", true, false).await?;
                let result = scenario(&h, case).await;
                h.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "I10 fluid scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(harness: &Harness, case: SpillCase) -> TestResult {
    const FLASK: &str = "oteryn:item.tibia.i2874";
    const GROUND_OBJECT: &str = "oteryn:item.tibia.i3264";
    const BAG: &str = "oteryn:item.tibia.i2854";
    let start_x = if case == SpillCase::TooFar { 3 } else { 6 };
    super::reset();
    prepare_current_session(harness).await?;
    let evidence = if case == SpillCase::LostAck {
        Some(super::house_transfer_fixtures::RecoverySource::start(harness).await?)
    } else {
        None
    };
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            deps.admitted.world_id,
            None,
        );
    let active = controller.active().ok_or("active generation")?;
    let index = active
        .native_gameplay()
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let (bytes, pins) = bundle_with_item_ids(
        (BAG, reference(BAG).ok_or("backpack definition")?.get() - 1),
        (
            GROUND_OBJECT,
            reference(GROUND_OBJECT)
                .ok_or("map object definition")?
                .get()
                - 1,
        ),
    );
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let start = TilePos {
        x: start_x,
        y: 0,
        floor: -7,
    };
    let map = boot(
        &bytes,
        &BootPins {
            map_revision: map_revision(&base),
            bundle: pins,
            start,
        },
        deps.admitted.world_id,
        deps.admitted.channel_id,
        |key| {
            Some(ItemDefinition {
                reference: reference(key)?,
                solid: Some(key == GROUND_OBJECT),
                blocks_projectile: false,
                pickupable: key == BAG,
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let cells = map
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        pin.qualified_room(),
        &map,
        deps.admitted.world_id,
        &cells,
    )?;
    let content_pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        pin.qualified_room().map_revision_digest(),
        (i32::from(start_x), 0, 7),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        content_pin,
    )
    .map_err(debug)?;
    let session = deps.admitted.game_session_id;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(
            deps.actor,
            MovementLocalPosition {
                x: i32::from(start_x),
                y: 0,
                floor: 7,
            },
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(harness, &authority);
    if let Some(evidence) = &evidence {
        owner.evidence = &evidence.evidence;
    }
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
    deps.initialize(&owner).await;
    let current = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?
        .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice())
        .execute(&harness.pool).await?;

    let entries = [(FLASK, 1), (FLASK, 1)];
    let count = if case == SpillCase::Empty { 2 } else { 1 };
    super::item_look_fixtures::seed_main_backpack(harness, &entries[..count]).await?;
    if case != SpillCase::Empty {
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
        "INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,7,encode($3,'hex')::uuid)",
    )
    .bind(id(71).as_slice())
    .bind(id(42).as_slice())
    .bind(id(73).as_slice())
    .execute(&mut *tx)
    .await?;
        tx.commit().await?;
    }

    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
            .ok_or("map and item use capabilities")?;

    let pos = TilePos { x: 7, ..start };
    let key = crate::map::view::placement_key(pos, 1).ok_or("map object placement")?;
    let placement = [base.digest().as_slice(), &key.to_be_bytes()].concat();
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement: placement.clone(),
            expected_revision: 0,
        })),
        use_with_position: None,
    })
    .map_err(debug)?;
    let source = Some(reference(FLASK).ok_or("vial definition")?);
    if case == SpillCase::Empty {
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(std::num::NonZeroU64::MIN)),
            use_with_position: None,
        })
        .map_err(debug)?;
        use super::item_craft_fixtures::{
            ExchangeOperands, SelectedTarget, exchange_with_operands,
        };
        let vial = source.ok_or("vial definition")?;
        let (_, reply, _) = exchange_with_operands(
            &owner,
            admitted,
            admitted.continuity.next_command_id,
            &payload,
            ExchangeOperands {
                current_source: Some(vial),
                source_offset: 1,
                selected_target: Some(SelectedTarget::Carried(vial)),
                ..Default::default()
            },
        )
        .await?;
        assert_eq!(reply, UseDisposition::NothingToUse);
        let vessels: Vec<(String, i16, i64)> = sqlx::query_as(
            "SELECT definition_production_key,lifecycle,quantity FROM game_item_instances
             WHERE item_instance_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid)
             ORDER BY item_instance_id",
        )
        .bind(id(71).as_slice())
        .bind(id(72).as_slice())
        .fetch_all(&harness.pool)
        .await?;
        assert_eq!(vessels, [(FLASK.into(), 1, 1), (FLASK.into(), 1, 1)]);
        let effects: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_item_fluid_states),
                    (SELECT count(*) FROM game_item_fluid_transitions),
                    (SELECT count(*) FROM game_item_fluid_splashes)",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(effects, (0, 0, 0));
        return Ok(());
    }
    if case == SpillCase::LostAck {
        return spill_across_resume(
            harness,
            &owner,
            admitted,
            &payload,
            source.ok_or("source vial reference")?,
        )
        .await;
    }
    let (_, reply, _) = super::item_craft_fixtures::exchange(
        &owner,
        admitted,
        admitted.continuity.next_command_id,
        &payload,
        source,
    )
    .await?;

    let vial: (String, i16, i64, Option<i16>) = sqlx::query_as(
        "SELECT i.definition_production_key,i.lifecycle,i.quantity,s.fluid_subtype
         FROM game_item_instances i LEFT JOIN game_item_fluid_states s USING(item_instance_id)
         WHERE i.item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    let transitions: Vec<(Vec<u8>, i16, i16)> = sqlx::query_as(
        "SELECT uuid_send(item_instance_id),fluid_before,fluid_after
         FROM game_item_fluid_transitions",
    )
    .fetch_all(&harness.pool)
    .await?;
    type Splash = (Vec<u8>, i16, i32, i64);
    let splashes = async || -> TestResult<Vec<Splash>> {
        Ok(sqlx::query_as(
            "SELECT placement,fluid_subtype,splash_item_id,
                    (extract(epoch FROM expires_at-created_at)*1000000)::bigint
             FROM game_item_fluid_splashes",
        )
        .fetch_all(&harness.pool)
        .await?)
    };

    if case == SpillCase::TooFar {
        assert_eq!(reply, UseDisposition::TooFar);
        assert_eq!(vial, (FLASK.into(), 1, 1, Some(7)));
        assert!(transitions.is_empty());
        assert!(splashes().await?.is_empty());
    } else {
        assert_eq!(reply, UseDisposition::Committed);
        assert_eq!(vial, (FLASK.into(), 1, 1, None));
        assert_eq!(transitions, [(id(71).to_vec(), 7, 0)]);
        // Crystal 201189f8 data-crystal/scripts/actions/other/fluids.lua:80-81 creates
        // splash 2886 with the source subtype. data/items/items.xml:6192-6203
        // (imports/canary/items-xml/items.xml:6170-6181 here) specifies its three stages.
        // The Filled pool is overdue by its two later stages (645 seconds), as after a long
        // pause: one tick removes it. The other pool goes through each stage on time.
        let (stages, overdue): (&[(i32, i64)], f64) = if case == SpillCase::DonorDecay {
            (&[(2886, 45), (2887, 45), (2888, 600)], 0.0)
        } else {
            (&[(2886, 45)], 645.0)
        };
        for &(item, seconds) in stages {
            assert_eq!(
                splashes().await?,
                [(placement.clone(), 7, item, seconds * 1_000_000)]
            );
            // Shift both timestamps by the same amount before driving the real expiry.
            let aged = sqlx::query(
                "UPDATE game_item_fluid_splashes
                 SET created_at=statement_timestamp()-make_interval(secs=>$1)-(expires_at-created_at),
                     expires_at=statement_timestamp()-make_interval(secs=>$1)",
            )
            .bind(overdue)
            .execute(&harness.pool)
            .await?;
            assert_eq!(aged.rows_affected(), 1);
            harness.root.await_ready().await?;
            assert_eq!(
                harness
                    .root
                    .expire_item_fluid_splashes(&authority, id(42), id(43))
                    .await?,
                1,
            );
        }
        let retained: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_item_fluid_splashes),
                    (SELECT count(*) FROM game_item_fluid_transitions)",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(retained, (0, 1));
    }
    Ok(())
}

async fn spill_across_resume(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    payload: &[u8],
    vial: std::num::NonZeroU32,
) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use crate::gameplay_transport::connection::ControlLossResult;
    use oteryn_protocol_oteryn::world_object::decode_use_result;
    use std::time::Duration;

    let command = admitted.continuity.next_command_id;
    let (lost, actual) = serve_spill(owner, admitted, command, payload, Some(vial)).await?;
    assert_eq!(lost.continuity.next_command_id, command + 1);
    let durable = async || -> TestResult<(i64, i64, i64)> {
        Ok(sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_item_fluid_states),
                    (SELECT count(*) FROM game_item_fluid_transitions),
                    (SELECT count(*) FROM game_item_fluid_splashes)",
        )
        .fetch_one(&h.pool)
        .await?)
    };
    assert_eq!(durable().await?, (0, 1, 1));
    h.root.await_ready().await?;
    assert_eq!(
        owner.lose_control(lost, Duration::ZERO, None).await,
        ControlLossResult::Recorded,
    );
    h.root.await_ready().await?;
    let resumed = resume_same_session(
        owner,
        lost.game_session_id,
        &RecoverySource::token(81)?,
        81,
        lost.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );
    assert_eq!(resumed.continuity.next_command_id, command + 1);
    let (after, result) = serve_spill(owner, resumed, command, &actual, None).await?;
    assert_eq!(after.continuity.next_command_id, command + 1);
    assert_eq!(
        decode_use_result(&result).map_err(debug)?,
        UseDisposition::Committed
    );
    assert_eq!(durable().await?, (0, 1, 1));
    Ok(())
}

async fn serve_spill(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    command: u64,
    payload: &[u8],
    lose_reply_for: Option<std::num::NonZeroU32>,
) -> TestResult<(
    crate::gameplay_transport::connection::AdmittedSession,
    Vec<u8>,
)> {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result,
        decode_snapshot_chunk, decode_wire_envelope, encode_client_command, item_view,
        world_object::{COMMAND_TYPE_USE_INTENT, decode_use_intent_target},
    };
    use tokio::io::AsyncWriteExt;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let server = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let client = async {
        let mut source = None;
        loop {
            let frame = read_frame(&mut client).await?;
            let message = decode_wire_envelope(&frame).map_err(debug)?;
            match message.message_type() {
                MessageType::SnapshotChunk if lose_reply_for.is_some() => {
                    for domain in decode_snapshot_chunk(message.payload()).map_err(debug)?.1 {
                        if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                            let items = item_view::decode_character_inventory(domain.payload)
                                .map_err(debug)?;
                            source = items
                                .entries
                                .iter()
                                .find(|item| Some(item.item_definition_ref) == lose_reply_for)
                                .map(|item| item.handle)
                                .or(source);
                        }
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let actual = if lose_reply_for.is_some() {
            let mut intent = decode_use_intent_target(
                admitted.continuity.selected_capabilities.as_slice(),
                payload,
            )
            .map_err(debug)?;
            intent.target = UseTarget::Item(source.ok_or("current vial handle")?);
            encode_item_use_intent(&intent).map_err(debug)?
        } else {
            payload.to_vec()
        };
        let wire = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: command,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: &actual,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &wire).await?;
        client.shutdown().await?;
        if lose_reply_for.is_some() {
            // Keep the read end open until the server finishes. The result
            // stays unread in this transport when it is dropped.
            return Ok::<_, Box<dyn std::error::Error>>(actual);
        }
        loop {
            let frame = read_frame(&mut client).await?;
            let message = decode_wire_envelope(&frame).map_err(debug)?;
            if message.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(message.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, command);
                assert_eq!(reply.status, CommandStatus::DuplicateReplay);
                return Ok(reply.payload.to_vec());
            }
        }
    };
    let (end, body) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::select! {
            done = super::fixture::join_two(server, client) => Ok::<_, Box<dyn std::error::Error>>(done),
            maintenance = super::item_craft_fixtures::maintain_ready(owner) => {
                maintenance?;
                Err("fixture holder maintenance stopped".into())
            }
        }
    }).await??;
    let ConnectionEnd::AdmittedThenDisconnected(after) = end else {
        return Err(format!("spill connection ended {end:?}").into());
    };
    Ok((after, body?))
}
