//! Pick up actual dispenser stacks by the handles published on reconnect.
use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::debug};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use std::time::Duration;

pub(super) async fn pickup(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    at: Position,
    item: std::num::NonZeroU32,
    expected: u8,
) -> TestResult<AdmittedSession> {
    // A move whose pass misses its deadline answers without an outcome and leaves the stack;
    // the player then moves it again.
    for _ in 0..3 {
        let (next, moved) = pickup_once(owner, admitted, at, item, expected).await?;
        admitted = next;
        if moved {
            return Ok(admitted);
        }
    }
    Err("the token stack never moved".into())
}

async fn pickup_once(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    at: Position,
    item: std::num::NonZeroU32,
    expected: u8,
) -> TestResult<(AdmittedSession, bool)> {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_command_result, decode_snapshot_body,
        decode_snapshot_chunk_framing, decode_wire_envelope, encode_client_command,
        item_view::{
            COMMAND_TYPE_ITEM_MOVE_INTENT, ItemHandle, ItemMoveDestination, ItemMoveIntent,
            ItemMoveOutcome, ItemMoveSelection, decode_item_move_result_with_equip_drop,
            encode_item_move_intent_for,
        },
        world_map::{
            MapDefinition, MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot,
        },
    };
    use tokio::io::AsyncWriteExt;

    let command = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let peer = async {
        let mut snapshot = Vec::new();
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&raw).map_err(debug)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    let (_, body) =
                        decode_snapshot_chunk_framing(envelope.payload()).map_err(debug)?;
                    snapshot.extend_from_slice(body);
                }
                MessageType::SnapshotCommit => break,
                _ => continue,
            }
        }
        let domains = decode_snapshot_body(&snapshot).map_err(debug)?;
        let map = domains
            .iter()
            .find(|domain| domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW)
            .ok_or("world map snapshot")?;
        let map = decode_world_map_snapshot(map.payload).map_err(debug)?;
        let cell = map
            .tiles
            .iter()
            .find(|cell| {
                cell.position.x == i32::from(at.x)
                    && cell.position.y == i32::from(at.y)
                    && cell.position.floor == -i16::from(at.floor)
            })
            .ok_or("visible token cell")?;
        let item = cell
            .items
            .iter()
            .find(|entry| entry.definition == MapDefinition::Item(item))
            .ok_or("visible token stack")?;
        assert_eq!(item.count, u32::from(expected));
        let MapOrigin::Handle(handle) = item.origin else {
            return Err("token pickup handle".into());
        };
        let payload = encode_item_move_intent_for(
            &ItemMoveIntent {
                source: ItemHandle::new(handle.get()).ok_or("token item handle")?,
                destination: ItemMoveDestination::MainBackpack,
            },
            ItemMoveSelection {
                container_tree: true,
                equip_drop: true,
                ..Default::default()
            },
        )
        .map_err(debug)?;
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: command,
                command_type: COMMAND_TYPE_ITEM_MOVE_INTENT,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&raw).map_err(debug)?;
            if envelope.message_type() != MessageType::CommandResult {
                continue;
            }
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, command);
            let moved = !reply.payload.is_empty();
            if moved {
                assert_eq!(
                    decode_item_move_result_with_equip_drop(reply.payload, true).map_err(debug)?,
                    ItemMoveOutcome::Moved
                );
            }
            client.shutdown().await?;
            return Ok::<_, Box<dyn std::error::Error>>(moved);
        }
    };
    let (end, outcome) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serve, peer),
    )
    .await?;
    let moved = outcome?;
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("token MOVE disconnected unexpectedly: {end:?}").into());
    };
    Ok((next, moved))
}
