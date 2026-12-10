//! Command 168 refusals, reconciliation and atomicity through live dispatch.
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelId, MovementLocalPosition, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, IDLE_LIVENESS,
    serve_admitted,
};
use oteryn_protocol_oteryn::{
    self as protocol,
    container_sort::{Request, SortKey},
};
use protocol::{CommandStatus, container_tree as tree};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[derive(Clone, Copy)]
enum Case {
    Malformed,
    MissingActor,
    MissingView,
    Synthetic,
    RateCap,
    Storage,
    Interrupted,
    LostReply,
    Expiry,
}

#[test]
fn malformed_sort_payload_refuses_with_original_order() -> TestResult {
    scenario(
        stringify!(malformed_sort_payload_refuses_with_original_order),
        Case::Malformed,
    )
}

#[test]
fn sort_without_actor_refuses_with_original_order() -> TestResult {
    scenario(
        stringify!(sort_without_actor_refuses_with_original_order),
        Case::MissingActor,
    )
}

#[test]
fn sort_without_view_refuses_with_original_order() -> TestResult {
    scenario(
        stringify!(sort_without_view_refuses_with_original_order),
        Case::MissingView,
    )
}

#[test]
fn synthetic_inbox_view_cannot_be_sorted() -> TestResult {
    scenario(
        stringify!(synthetic_inbox_view_cannot_be_sorted),
        Case::Synthetic,
    )
}

#[test]
fn sort_at_view_rate_cap_preserves_order() -> TestResult {
    scenario(
        stringify!(sort_at_view_rate_cap_preserves_order),
        Case::RateCap,
    )
}

#[test]
fn sort_receipt_storage_failure_disconnects_without_reordering() -> TestResult {
    scenario(
        stringify!(sort_receipt_storage_failure_disconnects_without_reordering),
        Case::Storage,
    )
}

#[test]
fn interrupted_recursive_sort_rolls_back_root_and_child() -> TestResult {
    scenario(
        stringify!(interrupted_recursive_sort_rolls_back_root_and_child),
        Case::Interrupted,
    )
}

#[test]
fn lost_sort_reply_reconciles_after_reconnect_with_one_receipt() -> TestResult {
    scenario(
        stringify!(lost_sort_reply_reconciles_after_reconnect_with_one_receipt),
        Case::LostReply,
    )
}

#[test]
fn expiry_sort_orders_timed_and_permanent_items_with_deterministic_ties() -> TestResult {
    scenario(
        stringify!(expiry_sort_orders_timed_and_permanent_items_with_deterministic_ties),
        Case::Expiry,
    )
}

fn scenario(name: &'static str, case: Case) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let harness = Harness::create_with_admission_seed(admin, "f_add0146", true, false).await?;
        let recovery = if matches!(case, Case::LostReply) {
            Some(RecoverySource::start(&harness).await?)
        } else {
            None
        };
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active")?;
        let room = pin.qualified_room().clone();
        let map = if matches!(case, Case::Synthetic) {
            let index = generation
                .native_gameplay()
                .and_then(|native| native.item_index())
                .ok_or("item index")?;
            let channel = ChannelId::decode(&id(43)).map_err(debug)?;
            Some(inbox_locker_map(world, channel, |key| {
                index.definition_ref("Item", key, "definition-r1")
            })?)
        } else {
            None
        };
        let frame_digest = map.as_ref().map_or_else(
            || pin.frame_binding().digest(),
            |map| map.frame_binding_digest(world),
        );
        let channel_pin = if let Some(map) = &map {
            ChannelContentPin::from_activation(
                world,
                1,
                generation.identity().server_artifact_digest(),
                generation.identity().client_artifact_digest(),
                frame_digest,
                map.map_revision_digest(),
                (7, 0, 7),
            )
        } else {
            pin.into_channel_pin()
        };
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 7,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        let cells = map
            .as_ref()
            .map(|map| map.movement_cells(deps.room.movement_cells()))
            .transpose()
            .map_err(debug)?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(generation);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        if let Some(cells) = &cells {
            owner.movement_cells = cells.into();
        }
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        if matches!(case, Case::LostReply) {
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    current.current_game_session_id(),
                    current.current_character_lease(),
                )
                .map_err(debug)?;
        }
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice()).bind(generation.identity().client_artifact_digest().as_slice()).bind(frame_digest.as_slice()).execute(&harness.pool).await?;

        item_look_fixtures::seed_main_backpack(
            &harness,
            &[
                ("oteryn:item.tibia.i3031", 3),
                ("oteryn:item.tibia.i2854", 1),
                ("oteryn:item.tibia.i3577", 7),
                ("oteryn:item.tibia.i3577", 3),
            ],
        )
        .await?;
        {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            for (seed, key, quantity) in [
                (75, "oteryn:item.tibia.i3031", 2),
                (76, "oteryn:item.tibia.i3577", 6),
            ] {
                sqlx::raw_sql(sqlx::AssertSqlSafe(
                    crate::durability::item_fee_burn::test_support::item(
                        seed,
                        key,
                        "definition-r1",
                        quantity,
                    ),
                ))
                .execute(&mut *tx)
                .await?;
                sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,encode($1,'hex')::uuid)").bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).bind(i64::from(seed-74)).execute(&mut *tx).await?;
            }
            tx.commit().await?;
        }
        let mut admitted = deps.admitted;
        admitted.item_fence = Some(fence);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let capabilities: &[u32] = if matches!(case, Case::Synthetic) {
            &[4, 6, 12, 14, 37, 62, 115, 146, 511, 694]
        } else {
            &[4, 6, 12, 14, 146]
        };
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            capabilities,
        )
        .ok_or("capabilities")?;
        assert!(admitted.continuity.selected_capabilities.contains(146));

        match case {
            Case::MissingActor => admitted.runtime_actor = None,
            Case::RateCap => {
                // Seed a retained window with room for Open only. A fixed future
                // instant keeps slow database round-trips from expiring the entries.
                let at = tokio::time::Instant::now() + Duration::from_secs(60);
                for _ in 0..9 {
                    assert!(admitted.continuity.item_view.view_commands.admit(at));
                }
            }
            Case::Storage | Case::Interrupted => inject_failure(&harness.pool, case).await?,
            Case::Expiry => {
                let mut tx = harness.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *tx)
                    .await?;
                for seed in [71, 74] {
                    sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,remaining_ms,state_revision) VALUES(encode($1,'hex')::uuid,60000,1)")
                        .bind(id(seed).as_slice()).execute(&mut *tx).await?;
                }
                tx.commit().await?;
            }
            _ => {}
        }
        let before = orders(&harness.pool).await?;
        assert_eq!(before[0], [74, 73, 72, 71].map(seed_hex));
        assert_eq!(before[1], [76, 75].map(seed_hex));
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let request = Request {
            view: 0,
            key: SortKey::StackSize,
            descending: false,
            recursive: true,
        };
        let pool = &harness.pool;
        let generation = admitted.continuity.connection_generation;
        let exercise = async move {
            if matches!(case, Case::MissingActor) {
                write_command(&mut client, generation, 1, 168, &request.encode()).await?;
                let frame = item_look_fixtures::read_frame(&mut client).await?;
                assert_eq!(
                    protocol::decode_wire_envelope(&frame)
                        .map_err(debug)?
                        .message_type(),
                    protocol::MessageType::ProtocolError
                );
                return Ok(());
            }
            let bag = read_snapshot(&mut client).await?;
            let mut command = 1;
            match case {
                Case::Synthetic => {
                    let opened = send(
                        &mut client,
                        generation,
                        command,
                        tree::COMMAND_TYPE_INBOX_CONTAINER_OPEN,
                        &[],
                    )
                    .await?;
                    assert_eq!(opened.0, CommandStatus::Accepted);
                    assert_eq!(
                        tree::decode_container_view_result(&opened.1).map_err(debug)?,
                        tree::ContainerViewOutcome::Opened
                    );
                    command += 1;
                }
                Case::MissingActor | Case::MissingView => {}
                _ => {
                    let open =
                        tree::encode_container_view_intent(&tree::ContainerViewIntent::Open {
                            handle: bag.ok_or("main backpack")?,
                            replace_view: None,
                        })
                        .map_err(debug)?;
                    let opened = send(&mut client, generation, command, 21, &open).await?;
                    assert_eq!(opened.0, CommandStatus::Accepted);
                    assert_eq!(
                        tree::decode_container_view_result(&opened.1).map_err(debug)?,
                        tree::ContainerViewOutcome::Opened
                    );
                    command += 1;
                }
            }
            match case {
                Case::Storage | Case::Interrupted => {
                    write_command(&mut client, generation, command, 168, &request.encode()).await?;
                    // The server closes on an unknown owner outcome. A command
                    // result here, including a rejection, fails the test.
                    assert!(!read_result_or_eof(&mut client).await?);
                }
                Case::LostReply => {
                    write_command(&mut client, generation, command, 168, &request.encode()).await?;
                    // Drop both directions as soon as the full sort frame is sent.
                    drop(client);
                    return Ok(());
                }
                Case::Expiry => {
                    // Tibia manual, Controls §4.1.10 (2026-09-28 capture):
                    // https://www.tibia.com/gameguides/?subtopic=manual&section=controls
                    // The exact tie and permanent-item rules are specified by
                    // docs/contracts/protocol-oteryn/v1/container-sort-v1.md.
                    for (descending, expected) in
                        [(false, [72, 71, 74, 73]), (true, [72, 73, 71, 74])]
                    {
                        let request = Request {
                            key: SortKey::Expiry,
                            descending,
                            recursive: false,
                            ..request
                        };
                        assert_eq!(
                            send(&mut client, generation, command, 168, &request.encode()).await?,
                            (CommandStatus::Accepted, vec![1])
                        );
                        assert_eq!(orders(pool).await?[0], expected.map(seed_hex));
                        command += 1;
                    }
                    client.shutdown().await?;
                }
                _ => {
                    let encoded = request.encode();
                    let payload = if matches!(case, Case::Malformed) {
                        &encoded[..3]
                    } else {
                        &encoded[..]
                    };
                    assert_eq!(
                        send(&mut client, generation, command, 168, payload).await?,
                        (CommandStatus::Rejected, vec![2])
                    );
                    client.shutdown().await?;
                }
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let end = run_connection(&mut server, admitted, &owner, exercise).await?;
        if matches!(case, Case::MissingActor) {
            assert!(
                matches!(
                    end,
                    ConnectionEnd::AdmittedThenClosed(
                        _,
                        protocol::FoundationProtocolError::UnknownMessageType
                    )
                ),
                "{end:?}"
            );
        } else if !matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)) {
            return Err(format!("expected disconnected sort connection, got {end:?}").into());
        }
        let expected_receipts = match case {
            Case::LostReply => {
                assert_eq!(
                    orders(&harness.pool).await?[0],
                    [72, 71, 74, 73].map(seed_hex)
                );
                let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
                    return Err("no retained sort connection".into());
                };
                assert_eq!(lost.continuity.next_command_id, 3);
                harness.root.await_ready().await?;
                assert_eq!(
                    owner
                        .lose_control_for_cause(lost, Duration::ZERO, None)
                        .await,
                    ControlLossResult::Recorded
                );
                let token = RecoverySource::token(82)?;
                let resumed =
                    resume_same_session(&owner, lost.game_session_id, &token, 82, capabilities)
                        .await?;
                let successor = resumed.continuity.connection_generation;
                assert_eq!(successor, generation + 1);
                assert_eq!(resumed.continuity.next_command_id, 3);
                let (mut server, mut client) = tokio::io::duplex(1 << 20);
                let exercise = async {
                    read_snapshot(&mut client).await?;
                    assert_eq!(
                        send(&mut client, successor, 2, 168, &request.encode()).await?,
                        (CommandStatus::DuplicateReplay, vec![1])
                    );
                    client.shutdown().await?;
                    Ok(())
                };
                run_connection(&mut server, resumed, &owner, exercise).await?;
                assert_eq!(
                    orders(&harness.pool).await?,
                    [
                        [72, 71, 74, 73].map(seed_hex).to_vec(),
                        [75, 76].map(seed_hex).to_vec(),
                    ]
                );
                1
            }
            Case::Expiry => {
                assert_eq!(orders(&harness.pool).await?[1], before[1]);
                2
            }
            _ => {
                assert_eq!(orders(&harness.pool).await?, before);
                0
            }
        };
        let receipts: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_item_container_sort_receipts")
                .fetch_one(&harness.pool)
                .await?;
        assert_eq!(receipts, expected_receipts);
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

// Use the authored bundle fixture with a locker one tile from the actor.
fn inbox_locker_map(
    world: WorldId,
    channel: ChannelId,
    definition: impl Fn(&str) -> Option<std::num::NonZeroU32>,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::boot::{BootPins, boot, tests::bundle_with_item_ids};
    use crate::map::facts::ItemDefinition;
    use crate::map::overlay::TilePos;

    let locker = "oteryn:item.tibia.i2854";
    let coin = "oteryn:item.tibia.i3031";
    let (bytes, mut pins) = bundle_with_item_ids(
        (
            locker,
            definition(locker).ok_or("locker definition")?.get() - 1,
        ),
        (coin, definition(coin).ok_or("coin definition")?.get() - 1),
    );
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
    let tile = bundle
        .sectors
        .iter_mut()
        .flat_map(|sector| &mut sector.tiles)
        .find(|tile| tile.x == 6)
        .ok_or("locker tile")?;
    tile.items.get_mut(1).ok_or("locker item")?.attrs.depot = Some(0);
    let bytes =
        oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
            .map_err(debug)?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    boot(
        &bytes,
        &BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: TilePos {
                x: 7,
                y: 0,
                floor: -7,
            },
        },
        world,
        channel,
        |key| {
            Some(ItemDefinition {
                reference: definition(key)?,
                solid: Some(key == locker),
                blocks_projectile: false,
                pickupable: key == coin,
                door: false,
            })
        },
    )
    .map_err(debug)
}

async fn run_connection(
    server: &mut DuplexStream,
    admitted: AdmittedSession,
    owner: &impl crate::gameplay_transport::connection::FreshAdmissionAuthority,
    exercise: impl Future<Output = TestResult>,
) -> TestResult<ConnectionEnd> {
    let serve = async move {
        let end = serve_admitted(server, admitted, owner, IDLE_LIVENESS).await;
        server.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(end)
    };
    let (end, ()) = tokio::time::timeout(Duration::from_secs(45), async {
        tokio::try_join!(serve, exercise)
    })
    .await??;
    Ok(end)
}

async fn read_snapshot(
    client: &mut DuplexStream,
) -> TestResult<Option<protocol::item_view::ItemHandle>> {
    let mut bag = None;
    loop {
        let frame = item_look_fixtures::read_frame(client).await?;
        let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            protocol::MessageType::SnapshotChunk => {
                let (_, domains) =
                    protocol::decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                for domain in domains {
                    if domain.domain_id == 9 {
                        bag = protocol::item_view::decode_character_inventory(domain.payload)
                            .map_err(debug)?
                            .main_backpack
                            .map(|entry| entry.handle);
                    }
                }
            }
            protocol::MessageType::SnapshotCommit => return Ok(bag),
            _ => {}
        }
    }
}

async fn write_command(
    client: &mut DuplexStream,
    generation: u64,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult {
    let frame = protocol::encode_client_command(
        generation,
        &protocol::ClientCommandValue {
            command_id: id,
            command_type: kind,
            payload,
        },
    )
    .map_err(debug)?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    Ok(())
}

async fn send(
    client: &mut DuplexStream,
    generation: u64,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    write_command(client, generation, id, kind, payload).await?;
    loop {
        let frame = item_look_fixtures::read_frame(client).await?;
        let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == protocol::MessageType::CommandResult {
            let result = protocol::decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}

async fn read_result_or_eof(client: &mut DuplexStream) -> TestResult<bool> {
    loop {
        match item_look_fixtures::read_frame(client).await {
            Ok(frame) => {
                if protocol::decode_wire_envelope(&frame)
                    .map_err(debug)?
                    .message_type()
                    == protocol::MessageType::CommandResult
                {
                    return Ok(true);
                }
            }
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::UnexpectedEof) =>
            {
                return Ok(false);
            }
            Err(error) => return Err(error),
        }
    }
}

async fn inject_failure(pool: &sqlx::PgPool, case: Case) -> TestResult {
    sqlx::raw_sql(
        "CREATE FUNCTION fail_container_sort() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF TG_OP = 'UPDATE' AND NOT EXISTS (
                SELECT 1 FROM game_item_container_entries
                WHERE placement_ordinal = 4 AND item_instance_id = TG_ARGV[0]::uuid
            ) THEN
                RAISE EXCEPTION 'root ordinal was not updated before the child' USING ERRCODE = '23514';
            END IF;
            RAISE EXCEPTION 'test interruption' USING ERRCODE = '57014';
        END $$",
    )
    .execute(pool)
    .await?;
    if matches!(case, Case::Storage) {
        sqlx::query(
            "CREATE TRIGGER fail_container_sort BEFORE INSERT ON game_item_container_sort_receipts
            FOR EACH ROW EXECUTE FUNCTION fail_container_sort()",
        )
        .execute(pool)
        .await?;
    } else {
        let root_first = seed_hex(72);
        let trigger = format!(
            "CREATE TRIGGER fail_container_sort BEFORE UPDATE ON game_item_nested_entries
            FOR EACH ROW EXECUTE FUNCTION fail_container_sort('{root_first}')"
        );
        sqlx::query(sqlx::AssertSqlSafe(trigger))
            .execute(pool)
            .await?;
    }
    Ok(())
}

fn seed_hex(seed: u8) -> String {
    id(seed).iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn orders(pool: &sqlx::PgPool) -> TestResult<[Vec<String>; 2]> {
    let root = sqlx::query_scalar(
        "SELECT replace(item_instance_id::text, '-', '')
        FROM game_item_container_entries ORDER BY placement_ordinal DESC",
    )
    .fetch_all(pool)
    .await?;
    let child = sqlx::query_scalar(
        "SELECT replace(item_instance_id::text, '-', '')
        FROM game_item_nested_entries ORDER BY placement_ordinal DESC",
    )
    .fetch_all(pool)
    .await?;
    Ok([root, child])
}
