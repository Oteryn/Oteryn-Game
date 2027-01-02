use tokio::io::AsyncWriteExt;
use super::fixture::debug;

use super::TestResult;

use crate::gameplay_transport::ComposedFreshAdmission;

use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, IDLE_LIVENESS,
    serve_admitted,
};

use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseTarget, encode_item_use_intent,
};

tokio::task_local! {
    pub(super) static CRAFT_INPUT_BARRIER: std::sync::Arc<tokio::sync::Barrier>;
}

pub(super) async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
    current_source: Option<std::num::NonZeroU32>,
) -> TestResult<(AdmittedSession, UseDisposition, Vec<u8>)> {
    exchange_selected(owner, admitted, command_id, payload, current_source, 0).await
}

pub(super) async fn exchange_selected(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
    current_source: Option<std::num::NonZeroU32>,
    source_offset: usize,
) -> TestResult<(AdmittedSession, UseDisposition, Vec<u8>)> {
    exchange_with_operands(
        owner, admitted, command_id, payload,
        ExchangeOperands { current_source, source_offset, ..Default::default() },
    )
    .await
}

pub(super) async fn exchange_carried(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
    current_source: Option<std::num::NonZeroU32>,
    current_target: Option<std::num::NonZeroU32>,
) -> TestResult<(AdmittedSession, UseDisposition, Vec<u8>)> {
    exchange_with_operands(
        owner, admitted, command_id, payload,
        ExchangeOperands {
            current_source,
            selected_target: current_target.map(SelectedTarget::Carried),
            ..Default::default()
        },
    )
    .await
}

#[derive(Clone, Copy)]
pub(super) enum SelectedTarget {
    Carried(std::num::NonZeroU32),
    OnMap(i32, i32, i16, u16),
}

#[derive(Default)]
pub(super) struct ExchangeOperands<'a> {
    pub(super) current_source: Option<std::num::NonZeroU32>,
    pub(super) source_offset: usize,
    pub(super) selected_target: Option<SelectedTarget>,
    pub(super) reply_received: Option<&'a tokio::sync::Notify>,
}

pub(super) async fn exchange_with_operands(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
    operands: ExchangeOperands<'_>,
) -> TestResult<(AdmittedSession, UseDisposition, Vec<u8>)> {
    let (admitted, disposition, actual) =
        exchange_for_receipt(owner, admitted, command_id, payload, operands).await?;
    Ok((admitted, disposition.ok_or("expected a USE reply")?, actual))
}

pub(super) async fn exchange_for_receipt(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
    operands: ExchangeOperands<'_>,
) -> TestResult<(AdmittedSession, Option<UseDisposition>, Vec<u8>)> {
    let ExchangeOperands { current_source, source_offset, selected_target, reply_received } = operands;
    use oteryn_protocol_oteryn::world_map::{MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot};
    use oteryn_protocol_oteryn::world_object::MapUseTarget;
    if owner.root.has_ready_demand() {
        owner.root.maintain_ready_once().await.map_err(debug)?;
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let client_task = async move {
        let mut map_revision = None;
        let mut source = None;
        let mut target = None;
        loop {
            let raw = super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = crate::foundation::decode_wire_envelope(&raw)?;
            if envelope.message_type() == crate::foundation::MessageType::SnapshotChunk {
                let (_, domains) = oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload())?;
                for domain in domains {
                    if domain.domain_id
                        == oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                    {
                        let inventory =
                            oteryn_protocol_oteryn::item_view::decode_character_inventory_with_equip_drop(
                                domain.payload,
                                admitted.continuity.selected_capabilities.contains(
                                    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_EQUIP_DROP_V1,
                                ),
                            )
                            .map_err(debug)?;
                        source = inventory
                            .entries
                            .iter()
                            .chain(inventory.equipment.iter().map(|entry| &entry.item))
                            .filter(|entry| Some(entry.item_definition_ref) == current_source)
                            .nth(source_offset)
                            .map(|entry| entry.handle);
                        if let Some(SelectedTarget::Carried(definition)) = selected_target {
                            target = inventory
                                .entries
                                .iter()
                                .find(|entry| entry.item_definition_ref == definition)
                                .map(|entry| entry.handle);
                        }
                    }
                    if domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW {
                        map_revision = Some(domain.revision);
                    }
                    if domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW
                        && let Some(SelectedTarget::OnMap(x, y, floor, appearance)) = selected_target
                    {
                        let map = decode_world_map_snapshot(domain.payload).map_err(debug)?;
                        target = map.tiles.iter()
                            .find(|tile| tile.position.x == x && tile.position.y == y && tile.position.floor == floor)
                            .and_then(|tile| tile.items.iter().filter(|item| item.appearance_id == appearance).find_map(|item| match item.origin {
                                MapOrigin::Handle(handle) => Some(handle),
                                _ => None,
                            }));
                    }
                }
            }
            if envelope.message_type() == crate::foundation::MessageType::SnapshotCommit { break; }
        }
        let actual = if current_source.is_some() || selected_target.is_some() {
            let mut intent = oteryn_protocol_oteryn::world_object::decode_use_intent_target(admitted.continuity.selected_capabilities.as_slice(), payload).map_err(debug)?;
            if current_source.is_some() {
                intent.target = UseTarget::Item(source.ok_or("current source handle")?);
            }
            if selected_target.is_some() {
                intent.use_with_map_item = Some(MapUseTarget::Item(target.ok_or("current map item handle")?));
            }
            encode_item_use_intent(&intent).map_err(debug)?
        } else { payload.to_vec() };
        if let Ok(barrier) = CRAFT_INPUT_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.wait().await;
            barrier.wait().await;
        }
        let frame = oteryn_protocol_oteryn::encode_client_command(admitted.continuity.connection_generation, &oteryn_protocol_oteryn::ClientCommandValue { command_id, command_type: 2, payload: &actual })?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        loop {
            let raw = match super::item_look_fixtures::read_frame(&mut client).await {
                Ok(raw) => raw,
                Err(error) if error.downcast_ref::<std::io::Error>()
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::UnexpectedEof) => {
                    return Ok((None, actual));
                }
                Err(error) => return Err(error),
            };
            let envelope = crate::foundation::decode_wire_envelope(&raw)?;
            if envelope.message_type() == crate::foundation::MessageType::ProtocolError {
                use oteryn_protocol_oteryn::{MessageType, ProtocolDisposition};
                assert_eq!(envelope.server_sequence(), 0);
                let error = oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())?;
                assert_eq!(error.related_command_id, command_id);
                assert_eq!(error.disposition, ProtocolDisposition::ResyncRequired);
                assert_eq!(error.error_code, crate::foundation::FoundationProtocolError::StateRevisionMismatch.code());
                let prior = map_revision.ok_or("resync without admitted map")?;
                let request = oteryn_protocol_oteryn::encode_resync_request(
                    admitted.continuity.connection_generation, 0, &[(STATE_DOMAIN_WORLD_MAP_VIEW, prior)],
                )?;
                client.write_u32(u32::try_from(request.len())?).await?;
                client.write_all(&request).await?;
                let mut replaced = false;
                loop {
                    let raw = super::item_look_fixtures::read_frame(&mut client).await?;
                    let frame = crate::foundation::decode_wire_envelope(&raw)?;
                    match frame.message_type() {
                        MessageType::SnapshotBegin | MessageType::StateDelta => {}
                        MessageType::SnapshotChunk => {
                            let (_, domains) = oteryn_protocol_oteryn::decode_snapshot_chunk(frame.payload())?;
                            for domain in domains {
                                assert_eq!(domain.domain_id, STATE_DOMAIN_WORLD_MAP_VIEW);
                                assert!(domain.revision > prior);
                                decode_world_map_snapshot(domain.payload).map_err(debug)?;
                                replaced = true;
                            }
                        }
                        MessageType::SnapshotCommit if replaced => break,
                        _ => return Err("unexpected map recovery frame".into()),
                    }
                }
                client.shutdown().await?;
                return Ok((Some(UseDisposition::StaleState), actual));
            }
            if envelope.message_type() == crate::foundation::MessageType::CommandResult {
                let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                if result.command_id == command_id {
                    // A USE that wrote nothing before the busy window ended is refused as busy.
                    let disposition = if result.payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL {
                        assert_eq!(result.status, oteryn_protocol_oteryn::CommandStatus::Rejected);
                        UseDisposition::Rejected
                    } else {
                        oteryn_protocol_oteryn::world_object::decode_use_result(result.payload).map_err(debug)?
                    };
                    if let Some(reply_received) = reply_received {
                        reply_received.notify_one();
                    }
                    client.shutdown().await?;
                    return Ok::<_, Box<dyn std::error::Error>>((Some(disposition), actual));
                }
            }
        }
    };
    use std::future::Future;
    use std::task::Poll;
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let mut serving = std::pin::pin!(serving);
    let mut client_task = std::pin::pin!(client_task);
    let mut end = None;
    let mut result = None;
    let mut maintenance = std::pin::pin!(maintain_ready(owner));
    tokio::time::timeout(std::time::Duration::from_secs(30), std::future::poll_fn(|context| {
        if let Poll::Ready(result) = maintenance.as_mut().poll(context) {
            return Poll::Ready(result);
        }
        if end.is_none() && let Poll::Ready(value) = serving.as_mut().poll(context) {
            end = Some(value);
        }
        if result.is_none() && let Poll::Ready(value) = client_task.as_mut().poll(context) {
            result = Some(value);
        }
        if end.is_some() && result.is_some() { Poll::Ready(Ok(())) } else { Poll::Pending }
    })).await??;
    let end = end.ok_or("server did not finish")?;
    let (result, actual) = result.ok_or("client did not finish")??;
    let ConnectionEnd::AdmittedThenDisconnected(admitted) = end else { return Err(format!("{end:?}").into()); };
    Ok((admitted, result, actual))
}

/// Stand in for the node maintenance driver while a fixture serves a connection.
pub(super) async fn maintain_ready(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    loop {
        if owner.root.has_ready_demand() {
            owner.root.maintain_ready_once().await.map_err(debug)?;
        }
        tokio::task::yield_now().await;
    }
}
