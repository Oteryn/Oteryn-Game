//! The first step shared by the Channel and House command routers.
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::durability::command_replay::{CommandReceipt, ReceiptKey};
use crate::foundation::{CommandId, CommandRef, CommandStatus, GameSessionId};
use oteryn_protocol_oteryn::{
    ClientCommandView, house_rotation, item_forge,
    world_object::{
        CAPABILITY_POTION_UTTERANCE_V1, UseDisposition, encode_use_result_with_utterance,
    },
};

struct ProbedCommand {
    reference: CommandRef,
    command_type: u32,
    payload: Vec<u8>,
}

tokio::task_local! {
    // The miss carried into the live route. The original wire is evidence for the
    // writer's receipt only. All authority still comes from the writer fence.
    static PROBED_COMMAND: ProbedCommand;
}

pub(in crate::gameplay_transport) fn probed(reference: CommandRef) -> bool {
    PROBED_COMMAND
        .try_with(|command| command.reference == reference)
        .unwrap_or(false)
}

pub(in crate::gameplay_transport) fn original_wire(
    reference: CommandRef,
    command_type: u32,
) -> Option<Vec<u8>> {
    PROBED_COMMAND
        .try_with(|command| {
            (command.reference == reference && command.command_type == command_type)
                .then(|| command.payload.clone())
        })
        .ok()
        .flatten()
}

pub(in crate::gameplay_transport::connection) async fn after_probe<F: Future>(
    session: GameSessionId,
    command: ClientCommandView<'_>,
    future: F,
) -> F::Output {
    if ReceiptKey::covers(command.command_type)
        && command.payload.len() <= oteryn_protocol_oteryn::world_object::MAX_USE_INTENT_BYTES
        && let Ok(id) = CommandId::new(command.command_id)
    {
        PROBED_COMMAND
            .scope(
                ProbedCommand {
                    reference: CommandRef::new(session, id),
                    command_type: command.command_type,
                    payload: command.payload.to_vec(),
                },
                future,
            )
            .await
    } else {
        future.await
    }
}

/// Probe without deciding what an unavailable read means for the reservation.
pub(in crate::gameplay_transport::connection) async fn probe(
    authority: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    command: ClientCommandView<'_>,
) -> Result<Option<CommandReceipt>, crate::durability::DurabilityError> {
    tokio::time::timeout(
        crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
        authority.replay_or_fence(admitted, command),
    )
    .await
    .map_err(|_| crate::durability::DurabilityError::Unavailable)?
}

pub(in crate::gameplay_transport::connection) async fn replay(
    authority: &impl FreshAdmissionAuthority,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<Dispatch> {
    let selected = admitted.continuity.selected_capabilities;
    if !ReceiptKey::covers(command.command_type) || !selected.command_selected(command.command_type)
    {
        return None;
    }
    let result = probe(authority, *admitted, command).await;
    if command.command_type == oteryn_protocol_oteryn::stash::COMMAND_TYPE_STASH_INTENT {
        use crate::gameplay_transport::stash::{receipt_reply, rejected_reply};
        use oteryn_protocol_oteryn::stash::decode_stash_query;

        let page = decode_stash_query(command.payload).map_or(0, |(intent, _)| intent.page);
        // Early replay carries only the immutable conversion, never a live stash page.
        let reply = match result {
            Ok(Some(CommandReceipt::Stash(receipt))) => receipt_reply(page, receipt),
            Ok(Some(_)) => rejected_reply(page),
            Err(_) => {
                // This is a fresh probe. Issued commands use the same probe
                // without converting its read error to a command result.
                rejected_reply(page)
            }
            Ok(None) => return None,
        };
        return Some(Dispatch::Stash(reply));
    }
    match result {
        Ok(Some(CommandReceipt::Stale)) => Some(match command.command_type {
            item_forge::COMMAND_TYPE_ITEM_FORGE =>
                super::item_forge::refusal(admitted, item_forge::RefusalReason::SessionStale),
            house_rotation::COMMAND => Dispatch::Reply(
                CommandStatus::Accepted,
                house_rotation::Reply::Applied(UseDisposition::StaleState).encode().unwrap_or_default(),
            ),
            oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE
            | oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT => Dispatch::Reply(
                CommandStatus::Accepted,
                oteryn_protocol_oteryn::world_object::encode_use_result(UseDisposition::StaleState).unwrap_or_default(),
            ),
            _ => Dispatch::Reply(CommandStatus::Rejected, Vec::new()),
        }),
        Ok(Some(CommandReceipt::Forge(result))) => Some(match result {
            Ok(result) => super::item_forge::reply(
                crate::gameplay_transport::item_forge::result_bytes(admitted, result),
            ),
            Err(reason) => super::item_forge::refusal(admitted, reason),
        }),
        Ok(Some(CommandReceipt::Payload(payload))) => {
            Some(Dispatch::Reply(CommandStatus::Accepted, payload))
        }
        Ok(Some(_)) if command.command_type == house_rotation::COMMAND => {
            Some(Dispatch::Reply(
                CommandStatus::Accepted,
                house_rotation::Reply::Applied(UseDisposition::Committed).encode().unwrap_or_default(),
            ))
        }
        Ok(Some(receipt)) => {
            let utterance = match receipt {
                CommandReceipt::ConditionPotion(potion)
                    if selected.contains(CAPABILITY_POTION_UTTERANCE_V1) =>
                {
                    Some(crate::gameplay_transport::item_use::condition_potion_utterance(potion))
                }
                _ => None,
            };
            Some(Dispatch::Reply(
                CommandStatus::Accepted,
                encode_use_result_with_utterance(UseDisposition::Committed, None, utterance)
                    .unwrap_or_default(),
            ))
        }
        Ok(None) => None,
        Err(_) => Some(super::super::serve::integrity::refusal(
            &selected,
            command.command_type,
        )),
    }
}

impl crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_> {
    /// Owner entry points also serve in-process commands. A wire miss already
    /// passed this step and proceeds directly to the live owner.
    pub(in crate::gameplay_transport) async fn probe_owner_receipt(
        &self,
        reference: CommandRef,
        command_type: u32,
        payload: &[u8],
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Result<Option<CommandReceipt>, crate::durability::DurabilityError> {
        if probed(reference) {
            return Ok(None);
        }
        self.root
            .replay_or_fence(
                ReceiptKey {
                    command: reference,
                    command_type,
                    payload,
                },
                fence,
            )
            .await
    }
}
