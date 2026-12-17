use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(super) async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payloads: &[Vec<u8>],
) -> TestResult<(Vec<UseDisposition>, AdmittedSession)> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    for (command_id, payload) in (admitted.continuity.next_command_id..).zip(payloads) {
        let frame = oteryn_protocol_oteryn::encode_client_command(
            1,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id,
                command_type: 2,
                payload,
            },
        )?;
        client
            .write_all(&u32::try_from(frame.len())?.to_be_bytes())
            .await?;
        client.write_all(&frame).await?;
    }
    client.shutdown().await?;
    let end = crate::gameplay_transport::connection::serve_admitted(
        &mut server,
        admitted,
        &WireOwner(owner),
        crate::gameplay_transport::connection::IDLE_LIVENESS,
    )
    .await;
    let crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(retained) =
        end
    else {
        return Err(format!("{end:?}").into());
    };
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let mut cursor = 0;
    let mut results = Vec::new();
    while cursor < output.len() {
        let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
        let frame =
            crate::foundation::decode_wire_envelope(&output[cursor + 4..cursor + 4 + length])?;
        if frame.message_type() == crate::foundation::MessageType::CommandResult {
            let result = oteryn_protocol_oteryn::decode_command_result(frame.payload())?;
            results.push(
                oteryn_protocol_oteryn::world_object::decode_use_result(result.payload)
                    .map_err(debug)?,
            );
        }
        cursor += 4 + length;
    }
    Ok((results, retained))
}

/// I12: a committed refine whose first inventory projection is rejected keeps its
/// command result, and the pending refresh publishes the inventory afterwards.
pub(super) async fn projection_retry(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    admitted: AdmittedSession,
    index: &ItemDefinitionIndex,
) -> TestResult {
    use super::super::item_look_fixtures::read_frame;
    use crate::foundation::{MessageType, decode_wire_envelope};
    use oteryn_protocol_oteryn::item_view::{
        STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory_with_equip_drop,
    };
    use oteryn_protocol_oteryn::world_object::{
        COMMAND_TYPE_USE_INTENT, MapUseTarget, UseTarget, decode_use_result, encode_item_use_intent,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, decode_command_result, decode_snapshot_chunk,
        decode_state_delta, encode_client_command,
    };

    // Domain 9 lists only the main backpack's own entries: carry the pick and
    // the two-stone stack there instead of in the nested bags.
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    for (seed, ordinal) in [(100, 2_i64), (110, 3)] {
        sqlx::query(
            "DELETE FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(seed).as_slice())
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($6,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice())
            .bind(ordinal).bind(id(seed + 2).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    // The selected capabilities include ITEM-EQUIP-DROP (12).
    let decode = |payload: &[u8]| decode_character_inventory_with_equip_drop(payload, true);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = crate::gameplay_transport::connection::serve_admitted(
            &mut server,
            admitted,
            &WireOwner(owner),
            crate::gameplay_transport::connection::IDLE_LIVENESS,
        )
        .await;
        drop(server);
        end
    };
    let client_task = async {
        let mut inventory = None;
        let mut revision = None;
        loop {
            let frame = read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&frame)?;
            match frame.message_type() {
                MessageType::SnapshotChunk => {
                    let (_, domains) = decode_snapshot_chunk(frame.payload())?;
                    for domain in domains {
                        if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                            inventory = Some(decode(domain.payload).map_err(debug)?);
                            revision = Some(domain.revision);
                        }
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let inventory = inventory.ok_or("initial inventory")?;
        let definition = |key: &str| {
            index
                .revision(key)
                .and_then(|revision| index.definition_ref("Item", key, revision))
                .ok_or("pinned item definition")
        };
        let pick = definition(oteryn_gameplay_items::mining::PICK)?;
        let shiny_stone = definition(oteryn_gameplay_items::mining::SHINY_STONE)?;
        let stone = inventory
            .entries
            .iter()
            .find(|item| item.item_definition_ref == shiny_stone)
            .ok_or("carried shiny stone")?
            .handle;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(pick),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(stone)),
            use_with_position: None,
        })
        .map_err(debug)?;
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: admitted.continuity.next_command_id,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
        )?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        let mut committed_sequence = None;
        loop {
            let frame = read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&frame)?;
            match frame.message_type() {
                MessageType::CommandResult => {
                    let result = decode_command_result(frame.payload())?;
                    assert_eq!(result.status, CommandStatus::Accepted);
                    assert_eq!(
                        decode_use_result(result.payload).map_err(debug)?,
                        UseDisposition::Committed
                    );
                    assert!(
                        committed_sequence
                            .replace(frame.server_sequence())
                            .is_none()
                    );
                }
                MessageType::StateDelta => {
                    let delta = decode_state_delta(frame.payload())?;
                    if delta.domain_id != STATE_DOMAIN_CHARACTER_INVENTORY {
                        continue;
                    }
                    // The rejected projection left the snapshot revision live.
                    assert_eq!(Some(delta.base_revision), revision);
                    assert!(
                        frame.server_sequence()
                            > committed_sequence.ok_or("committed reply precedes inventory")?
                    );
                    let updated = decode(delta.payload).map_err(debug)?;
                    // The stone stack of two keeps its handle; one reward handle is new.
                    assert!(updated.entries.iter().any(|item| item.handle == stone));
                    assert_eq!(
                        updated
                            .entries
                            .iter()
                            .filter(|item| {
                                inventory
                                    .entries
                                    .iter()
                                    .all(|prior| prior.handle != item.handle)
                            })
                            .count(),
                        1,
                        "one reward handle is published",
                    );
                    break;
                }
                _ => {}
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, client_result) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(serving, client_task)
    })
    .await?;
    client_result?;
    assert_eq!(REJECTED_PROJECTIONS.get(), 1);
    assert_eq!(harness.count("game_pick_refinements").await?, 1);
    assert_eq!(petrologist(harness).await?, vec![1]);
    eprintln!("MINING_PICK_PROJECTION_RETRY_OK");
    Ok(())
}
