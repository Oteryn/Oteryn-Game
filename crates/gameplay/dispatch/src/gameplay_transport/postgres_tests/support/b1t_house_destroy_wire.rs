use super::TestResult;
use super::b1t_house_destroy_fixtures::Case;
use super::fixture::{Harness, debug, id};
use crate::foundation::{CommandId, CommandRef, MessageType, decode_wire_envelope};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{AdmittedSession, ConnectionEnd, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::world_object::{COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, UseIntent, UseTarget, decode_use_result, encode_item_use_intent};
use oteryn_protocol_oteryn::{ClientCommandValue, CommandStatus, decode_command_result, decode_snapshot_chunk, encode_client_command, item_view, world_map};
use tokio::io::AsyncWriteExt;

pub(super) async fn exchange(h: &Harness, owner: &ComposedFreshAdmission<'_, '_, '_>, admitted: AdmittedSession, case: Case) -> TestResult {
    let command_id = admitted.continuity.next_command_id;
    let last_sequence = admitted.continuity.server_sequence;
    let active = owner.active_generation.ok_or("active House generation")?;
    let index = active.native_gameplay().and_then(|native| native.item_index()).ok_or("native House item index")?;
    let weapon = index.definition_ref("Item", "oteryn:item.tibia.i3280", "definition-r1").ok_or("destroy weapon definition")?;
    let target_key = match case { Case::ResidentLostAck(2296) => "oteryn:item.tibia.i2296", Case::ResidentLostAck(4995) => "oteryn:item.tibia.i4995", _ => "oteryn:item.tibia.i2295" };
    let target = index.definition_ref("Item", target_key, "definition-r1").ok_or("destroy target definition")?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async { let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await; drop(server); end };
    let driving = async {
        let mut weapon_handle = None; let mut target_handle = None;
        loop {
            let frame = read_frame(&mut client).await?; let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory = item_view::decode_character_inventory(domain.payload).map_err(debug)?;
                        weapon_handle = inventory.entries.into_iter().find(|entry| entry.item_definition_ref == weapon).map(|entry| entry.handle).or(weapon_handle);
                    } else if domain.domain_id == world_map::STATE_DOMAIN_WORLD_MAP_VIEW {
                        let map = world_map::decode_world_map_snapshot(domain.payload).map_err(debug)?;
                        target_handle = map.tiles.into_iter().flat_map(|tile| tile.items).find_map(|item| match (item.definition, item.origin) { (world_map::MapDefinition::Item(definition), world_map::MapOrigin::Handle(handle)) if definition == target => Some(handle), _ => None }).or(target_handle);
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit { write_frame(&mut client, &frame).await?; break; }
        }
        let weapon_handle = weapon_handle.ok_or("snapshot destroy weapon")?;
        // A Channel-scoped view intentionally cannot project House interior furniture. Reusing a
        // real current handle drives the unchanged Channel validator/fall-through rejection while
        // the durable assertions prove the House item was not admitted for mutation.
        let map_target = target_handle.unwrap_or(weapon_handle);
        let intent = UseIntent { target: UseTarget::Item(weapon_handle), use_with: None, use_with_map_item: Some(MapUseTarget::Item(map_target)), use_with_position: None };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        let command = encode_client_command(admitted.continuity.connection_generation, &ClientCommandValue { command_id, command_type: COMMAND_TYPE_USE_INTENT, payload: &payload }).map_err(debug)?;
        write_frame(&mut client, &command).await?;
        if matches!(case, Case::ResidentLostAck(_)) { drop(client); Ok::<_, Box<dyn std::error::Error>>((payload, None)) } else {
            loop {
                let frame = read_frame(&mut client).await?; let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() != MessageType::CommandResult { continue; }
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                if result.command_id == command_id { client.shutdown().await?; return Ok((payload, Some((result.status, decode_use_result(result.payload).map_err(debug)?)))); }
            }
        }
    };
    let (end, driven) = tokio::time::timeout(std::time::Duration::from_secs(30), super::fixture::join_two(serving, driving)).await?;
    let (payload, terminal) = driven?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else { return Err(format!("House destroy connection ended with {end:?}").into()); };
    let expected = if matches!(case, Case::Resident | Case::ResidentLostAck(_)) { UseDisposition::Committed } else { UseDisposition::Rejected };
    if let Some((status, disposition)) = terminal {
        assert_eq!(disposition, expected);
        assert_eq!(status, if expected == UseDisposition::Committed { CommandStatus::Accepted } else { CommandStatus::Rejected });
    } else {
        use crate::gameplay_transport::connection::ControlLossResult;
        let reference = CommandRef::new(lost.game_session_id, CommandId::new(command_id).map_err(debug)?);
        assert!(owner.states.command_ingress.pending_reconciliation(reference), "the committed command must still await transport reconciliation before control loss");
        h.root.await_ready().await?;
        assert_eq!(owner.lose_control(lost, std::time::Duration::ZERO, None).await, ControlLossResult::Recorded);
        let (_successor, replay) = super::item_mutation_receipt::resume_replay_command(owner, lost, reference, COMMAND_TYPE_USE_INTENT, &payload, last_sequence).await?;
        assert_eq!(decode_use_result(&replay).map_err(debug)?, UseDisposition::Committed);
    }
    let durable: (i64, i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_house_furniture_destroy_receipts), (SELECT count(*) FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid), (SELECT count(*) FROM game_item_house_interior_locations WHERE item_instance_id=encode($1,'hex')::uuid)").bind(id(72).as_slice()).fetch_one(&h.pool).await?;
    if expected == UseDisposition::Committed { assert_eq!(durable, (1, 0, 0)); } else {
        assert_eq!(durable, (0, 1, 1));
        assert!(owner.states.command_ingress.pending_use_receipt(lost.game_session_id, lost.item_fence).is_none());
    }
    Ok(())
}
