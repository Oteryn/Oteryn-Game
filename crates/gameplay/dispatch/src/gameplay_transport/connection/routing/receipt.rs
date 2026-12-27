//! The first step shared by the Channel and House command routers.
use super::super::{AdmittedSession, FreshAdmissionAuthority};
use super::Dispatch;
use crate::durability::{
    DurabilityError,
    command_replay::{CommandReceipt, ReceiptKey},
};
use crate::foundation::{CommandId, CommandRef, CommandStatus, GameSessionId};
use crate::gameplay_transport::{HolderBusy, ReceiptOutcome, ReceiptReadFailure, checkout_outcome};
use oteryn_protocol_oteryn::{
    ClientCommandView, house_rotation, item_forge, quick_loot,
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

pub(in crate::gameplay_transport) fn probed_wire(reference: CommandRef) -> Option<Vec<u8>> {
    PROBED_COMMAND
        .try_with(|command| {
            (command.reference == reference).then(|| command.payload.clone())
        })
        .ok()
        .flatten()
}

pub(in crate::gameplay_transport::connection) async fn after_probe<F: Future>(
    session: GameSessionId,
    command: ClientCommandView<'_>,
    future: F,
) -> F::Output {
    use oteryn_protocol_oteryn::task_board;
    // Task Board has its own durable receipt reader, but still binds the live
    // reservation to the original wire before allowing the writer to run.
    let task_board_receipt = matches!(
        command.command_type,
        task_board::COMMAND_TYPE_TASK_BOARD
            | task_board::full::COMMAND_WEEKLY_RESULTS
            | task_board::full::COMMAND_ELITE_BOUNTY
            | task_board::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN
    );
    if (ReceiptKey::covers(command.command_type) || task_board_receipt)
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

pub(in crate::gameplay_transport::connection) type Replay =
    Result<ReceiptOutcome<Dispatch>, HolderBusy>;

// Keep the authority's receipt future out of the Channel and House poll frames.
#[inline(never)]
pub(in crate::gameplay_transport::connection) fn replay<'a>(
    authority: &'a impl FreshAdmissionAuthority,
    admitted: &'a AdmittedSession,
    command: ClientCommandView<'a>,
    deadline: tokio::time::Instant,
) -> std::pin::Pin<Box<impl Future<Output = Replay> + 'a>> {
    Box::pin(async move {
        let selected = admitted.continuity.selected_capabilities;
        if !ReceiptKey::covers(command.command_type)
            || !selected.command_selected(command.command_type)
        {
            return Ok(ReceiptOutcome::not_issued());
        }
        if command.command_type == quick_loot::COMMAND_TYPE_QUICK_LOOT_V2 {
            let Ok((version, _)) = quick_loot::decode_quick_loot_target_request(command.payload) else {
                return Ok(ReceiptOutcome::not_issued());
            };
            if version == quick_loot::QuickLootTargetVersion::V2
                && !selected.contains(quick_loot::CAPABILITY_QUICK_LOOT_V2)
            {
                return Ok(ReceiptOutcome::not_issued());
            }
        }
        // One checkout per turn. The serve loop owns the ordinal and the
        // holder ticket and can process ACKs before the next attempt.
        let result = crate::gameplay_transport::within_operation(
            deadline,
            authority.replay_or_fence(*admitted, command),
        )
        .await
        .unwrap_or(Err(DurabilityError::RootPassDeadlineExceeded));
        if let Err(error) = &result
            && let Some(busy) = checkout_outcome(error)
        {
            return Err(busy);
        }
        if command.command_type == oteryn_protocol_oteryn::stash::COMMAND_TYPE_STASH_INTENT {
            use crate::gameplay_transport::stash::{receipt_reply, rejected_reply};
            use oteryn_protocol_oteryn::stash::decode_stash_query;
            let page = decode_stash_query(command.payload).map_or(0, |(intent, _)| intent.page);
            return Ok(match result {
                Ok(Some(CommandReceipt::Stash(receipt))) =>
                    ReceiptOutcome::Committed(Dispatch::Stash(receipt_reply(page, receipt))),
                Ok(Some(_)) => ReceiptOutcome::Committed(Dispatch::Stash(rejected_reply(page))),
                Ok(None) => ReceiptOutcome::not_issued(),
                Err(error) => ReceiptOutcome::ReceiptReadFailed(read_failure(&error)),
            });
        }
        Ok(match result {
            Ok(Some(CommandReceipt::Stale)) => match command.command_type {
                item_forge::COMMAND_TYPE_ITEM_FORGE => ReceiptOutcome::Committed(
                    super::item_forge::refusal(admitted, item_forge::RefusalReason::SessionStale),
                ),
                house_rotation::COMMAND => encoded_receipt(
                    house_rotation::Reply::Applied(UseDisposition::StaleState)
                        .encode()
                        .ok_or(ReceiptReadFailure::Unavailable),
                ),
                oteryn_protocol_oteryn::item_rotate::COMMAND_TYPE_ITEM_ROTATE
                | oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT => {
                    encoded_receipt(oteryn_protocol_oteryn::world_object::encode_use_result(
                        UseDisposition::StaleState,
                    ))
                }
                _ => {
                    ReceiptOutcome::Committed(Dispatch::Reply(CommandStatus::Rejected, Vec::new()))
                }
            },
            Ok(Some(CommandReceipt::Forge(result))) => ReceiptOutcome::Committed(match result {
                Ok(result) => super::item_forge::reply(
                    crate::gameplay_transport::item_forge::result_bytes(admitted, result),
                ),
                Err(reason) => super::item_forge::refusal(admitted, reason),
            }),
            Ok(Some(CommandReceipt::Payload(payload))) => {
                ReceiptOutcome::Committed(Dispatch::Reply(CommandStatus::Accepted, payload))
            }
            Ok(Some(_)) if command.command_type == house_rotation::COMMAND => encoded_receipt(
                house_rotation::Reply::Applied(UseDisposition::Committed)
                    .encode()
                    .ok_or(ReceiptReadFailure::Unavailable),
            ),
            Ok(Some(receipt)) => {
                let utterance = match receipt {
                    CommandReceipt::ConditionPotion(potion)
                        if selected.contains(CAPABILITY_POTION_UTTERANCE_V1) =>
                    {
                        Some(
                            crate::gameplay_transport::item_use::condition_potion_utterance(potion),
                        )
                    }
                    _ => None,
                };
                encoded_receipt(encode_use_result_with_utterance(
                    UseDisposition::Committed,
                    None,
                    utterance,
                ))
            }
            Ok(None) => ReceiptOutcome::not_issued(),
            Err(error) => ReceiptOutcome::ReceiptReadFailed(read_failure(&error)),
        })
    })
}

fn read_failure(error: &DurabilityError) -> ReceiptReadFailure {
    match error {
        DurabilityError::RootPassDeadlineExceeded => ReceiptReadFailure::Deadline,
        _ => ReceiptReadFailure::Unavailable,
    }
}

fn encoded_receipt<E>(payload: Result<Vec<u8>, E>) -> ReceiptOutcome<Dispatch> {
    match payload {
        Ok(payload) => ReceiptOutcome::Committed(Dispatch::Reply(CommandStatus::Accepted, payload)),
        Err(_) => ReceiptOutcome::ReceiptReadFailed(ReceiptReadFailure::Unavailable),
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
    ) -> Result<Option<CommandReceipt>, DurabilityError> {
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

/// Retain the original wire before handing a recoverable mutation to its owner.
pub(super) fn remember_house_guild_command(
    authority: &impl FreshAdmissionAuthority,
    admitted: &AdmittedSession,
    command: ClientCommandView<'_>,
) -> Option<()> {
    if let Some(ledger) = authority.session_commands() {
        let reference = CommandRef::new(admitted.game_session_id, CommandId::new(command.command_id).ok()?);
        ledger.remember_use_wire(reference, command.payload)?;
    }
    Some(())
}
