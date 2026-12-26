//! Exaltation Forge composition: authenticated command, retained receipt, then native mutation.
use super::{
    ComposedFreshAdmission,
    connection::AdmittedSession,
    item_view::{ItemKey, SessionItemView},
    session_ingress::UseReceipt,
};
use crate::durability::{
    DurabilityError,
    character_forge_dust::{ForgeDustLimitError, ForgeRecovery, ForgeReply, ForgeResolvedItems},
    command_replay::{CommandReceipt, ReceiptKey},
    item_transfer::CurrentCharacterItemFence,
};
use crate::foundation::{CommandId, CommandRef};
use oteryn_protocol_oteryn::{
    item_forge::{CAPABILITY_ITEM_FORGE_V1, COMMAND_TYPE_FORGE_DUST_QUERY, COMMAND_TYPE_ITEM_FORGE, Operation, RefusalReason, Request},
    refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1,
};

pub(super) fn refusal_detail(admitted: &AdmittedSession, reason: RefusalReason) -> Option<Vec<u8>> {
    admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_REFUSAL_DETAIL_V1)
        .then(|| reason.encode().to_vec())
}

pub(super) fn is_command(command_type: u32) -> bool {
    matches!(command_type, COMMAND_TYPE_ITEM_FORGE | COMMAND_TYPE_FORGE_DUST_QUERY)
}

pub(super) fn result_bytes(admitted: &AdmittedSession, result: ForgeReply) -> Vec<u8> {
    let reason = match result.refusal {
        // Earlier servers stored this terminal receipt as Busy. Its immutable
        // legacy reason distinguishes it from a retryable refusal on every replay.
        Some(RefusalReason::Busy) if result.payload["reason"] == "COOLDOWN" => {
            Some(RefusalReason::Cooldown)
        }
        reason => reason,
    };
    if let Some(detail) = reason.and_then(|reason| refusal_detail(admitted, reason)) {
        return detail;
    }
    result.payload.to_string().into_bytes()
}

macro_rules! authority_methods {
    () => {
        fn item_forge_available(&self) -> bool {
            false
        }
        fn item_forge_balance(
            &self,
            _admitted: AdmittedSession,
            _command_id: u64,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { Some(Vec::new()) }
        }
        fn item_forge(
            &self,
            _admitted: AdmittedSession,
            _command_id: u64,
            _request: oteryn_protocol_oteryn::item_forge::Request,
            _item_view: Option<&crate::gameplay_transport::item_view::SessionItemView>,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { Some(Vec::new()) }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn item_forge_available(&self) -> bool {
            self.active_generation
                .and_then(|generation| generation.native_gameplay())
                .is_some()
        }
        async fn item_forge_balance(
            &self,
            admitted: AdmittedSession,
            command_id: u64,
        ) -> Option<Vec<u8>> {
            item_forge::balance(self, admitted, command_id).await
        }
        async fn item_forge(
            &self,
            admitted: AdmittedSession,
            command_id: u64,
            request: oteryn_protocol_oteryn::item_forge::Request,
            item_view: Option<&crate::gameplay_transport::item_view::SessionItemView>,
        ) -> Option<Vec<u8>> {
            item_forge::execute(self, admitted, command_id, request, item_view).await
        }
    };
}
pub(super) use composed_methods;

pub(super) async fn balance(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
) -> Option<Vec<u8>> {
    let refused = |reason| Some(refusal_detail(&admitted, reason).unwrap_or_default());
    let (Some(fence), Some(actor), Ok(id)) = (
        admitted.item_fence,
        admitted.runtime_actor,
        CommandId::new(command_id),
    ) else {
        return refused(RefusalReason::SessionStale);
    };
    if !admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_ITEM_FORGE_V1)
        || fence.game_session_id != admitted.game_session_id
        || fence.connection_generation.get() != admitted.continuity.connection_generation
    {
        return refused(RefusalReason::InvalidRequest);
    }
    {
        let runtime = owner.runtime.lock().await;
        let binding = runtime.binding();
        if admitted.world_id != binding.world_id()
            || Some(admitted.channel_id) != binding.channel_id()
            || fence.runtime_scope != binding.runtime_scope()
            || fence.scope_ownership_generation != binding.scope_generation()
            || runtime.owner_fence().is_err()
            || runtime
                .player_control_facts(actor, admitted.game_session_id)
                .is_err()
        {
            return refused(RefusalReason::SessionStale);
        }
    }
    match owner
        .root
        .read_current_forge_dust(
            owner.character,
            owner.holder,
            fence,
            CommandRef::new(admitted.game_session_id, id),
        )
        .await
    {
        Ok(value) => Some(value.to_string().into_bytes()),
        Err(ForgeDustLimitError::Unavailable(_)) => refused(RefusalReason::Busy),
        Err(error) => refused(domain_refusal(&error)),
    }
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    request: Request,
    item_view: Option<&SessionItemView>,
) -> Option<Vec<u8>> {
    let refused = |reason| Some(refusal_detail(&admitted, reason).unwrap_or_default());
    let (Some(fence), Ok(id)) = (admitted.item_fence, CommandId::new(command_id)) else {
        return refused(RefusalReason::SessionStale);
    };
    let Some(intent) = request.encode() else {
        return refused(RefusalReason::InvalidRequest);
    };
    if !admitted.continuity.selected_capabilities.contains(CAPABILITY_ITEM_FORGE_V1)
        || fence.game_session_id != admitted.game_session_id
        || fence.connection_generation.get() != admitted.continuity.connection_generation
    {
        return refused(RefusalReason::InvalidRequest);
    }
    let command = CommandRef::new(admitted.game_session_id, id);
    if request.operation == Operation::QueryHistory {
        return history(owner, &admitted, fence, command, request, &intent).await;
    }
    // A direct owner caller may share the holder with another command. Retry
    // only the read under the existing command budget, before acquiring the lane.
    let receipt = super::AdmissionRetryBudget::for_command(owner.root)
        .retry_command_guard(async || {
            owner
                .probe_owner_receipt(command, COMMAND_TYPE_ITEM_FORGE, &intent, fence)
                .await
        })
        .await;
    match receipt {
        Ok(Some(CommandReceipt::Forge(Ok(result)))) => return Some(result_bytes(&admitted, result)),
        Ok(Some(CommandReceipt::Forge(Err(reason)))) => return refused(reason),
        Ok(Some(CommandReceipt::Stale)) => return refused(RefusalReason::SessionStale),
        Ok(None) => {}
        Ok(Some(_)) | Err(_) => return refused(RefusalReason::Busy),
    }
    // A reservation COMMIT with an unknown outcome that the receipt read proves
    // prepared, but not applied, finishes on a fresh lane with its own issuance
    // window. The rerun reuses the stored reservation and its charged attempt.
    let attempt = async |remember| {
        // Whoever holds the lane may not queue for the connection. The place is taken before it,
        // so an owner who waits only delays a step here and does not refuse it.
        let until = tokio::time::Instant::now() + super::COMMAND_HOLDER_WINDOW;
        let _place = owner.root.holder_waiter_by(until);
        let (reply, _) = crate::durability::DurabilityRoot::with_step_turns(
            until,
            on_lane(owner, &admitted, fence, command, request, &intent, item_view, remember),
        )
        .await;
        reply
    };
    match attempt(true).await {
        Ok(reply) => reply,
        Err(ReservationPrepared) => match super::with_fresh_command_window(attempt(false)).await {
            Ok(reply) => reply,
            // As in recovery: only preparation committed, and a new ordinal can finish it.
            Err(ReservationPrepared) => refused(RefusalReason::Busy),
        },
    }
}

/// A look: it takes no mutation lane, probes no receipt and never waits for the write holder.
async fn history(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    request: Request,
    intent: &[u8],
) -> Option<Vec<u8>> {
    let refused = |reason| Some(refusal_detail(admitted, reason).unwrap_or_default());
    let Some(actor) = admitted.runtime_actor else {
        return refused(RefusalReason::SessionStale);
    };
    {
        let runtime = owner.runtime.lock().await;
        let binding = runtime.binding();
        if admitted.world_id != binding.world_id()
            || Some(admitted.channel_id) != binding.channel_id()
            || fence.runtime_scope != binding.runtime_scope()
            || fence.scope_ownership_generation != binding.scope_generation()
            || runtime.owner_fence().is_err()
        {
            return refused(RefusalReason::SessionStale);
        }
        if owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .is_none()
        {
            return refused(RefusalReason::CapabilityUnavailable);
        }
        if !runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
            || super::item_ref_admission::pinned_index(&runtime, owner.active_generation).is_none()
        {
            return refused(RefusalReason::ControlUnavailable);
        }
    }
    // A reconnect that finds this command pending answers it in `recover_pending`.
    let ingress = &owner.states.command_ingress;
    if ingress.remember_use_wire(command, intent).is_some() {
        ingress.set_use_receipt(command, Some(UseReceipt::Forge(fence)));
    }
    match owner
        .root
        .read_forge_history(
            owner.character,
            owner.holder,
            fence,
            command,
            request.history_limit,
        )
        .await
    {
        Ok(entries) => Some(result_bytes(admitted, entries.into())),
        Err(error) => refused(domain_refusal(&error)),
    }
}

/// The receipt read proved that only the reservation of this command committed.
struct ReservationPrepared;

// The lane attempt keeps the caller's checked command identity instead of re-deriving it.
#[allow(clippy::too_many_arguments)]
async fn on_lane(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    request: Request,
    intent: &[u8],
    item_view: Option<&SessionItemView>,
    remember: bool,
) -> Result<Option<Vec<u8>>, ReservationPrepared> {
    let refused = |reason| Ok(Some(refusal_detail(admitted, reason).unwrap_or_default()));
    let Some(actor) = admitted.runtime_actor else {
        return refused(RefusalReason::SessionStale);
    };
    // The item mutation lane precedes Channel and database locks.
    let Some(permit) = owner.optional_spell_lane_permit().await else {
        return refused(RefusalReason::Busy);
    };
    {
        let runtime = owner.runtime.lock().await;
        let binding = runtime.binding();
        if admitted.world_id != binding.world_id()
            || Some(admitted.channel_id) != binding.channel_id()
            || fence.runtime_scope != binding.runtime_scope()
            || fence.scope_ownership_generation != binding.scope_generation()
            || runtime.owner_fence().is_err()
        {
            return refused(RefusalReason::SessionStale);
        }
    }
    // Resolve transient handles only after the durable historical probe.
    let resolved_items = request
        .first_item
        .zip(request.second_item)
        .and_then(|(first, second)| {
            let view = item_view?;
            let (ItemKey::Instance(first), ItemKey::Instance(second)) =
                (view.resolve(first)?, view.resolve(second)?)
            else {
                return None;
            };
            Some(ForgeResolvedItems { first, second })
        });
    if owner.states.spell_states.lock().await.is_dead(actor) {
        return refused(RefusalReason::CharacterDead);
    }
    let Some(native) = owner.active_generation.and_then(|generation| generation.native_gameplay()) else {
        return refused(RefusalReason::CapabilityUnavailable);
    };
    let index = {
        let runtime = owner.runtime.lock().await;
        if !runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return refused(RefusalReason::ControlUnavailable);
        }
        let Some(index) = super::item_ref_admission::pinned_index(&runtime, owner.active_generation)
        else {
            return refused(RefusalReason::ControlUnavailable);
        };
        index
    };
    if let Err(reason) = super::forge_world_open::within_reach(owner, &permit, actor, index).await {
        return refused(reason);
    }
    // The service resolves coins and cores internally, so it cannot consume an offered trade item.
    if request.operation.changes_inventory()
        && !owner
            .states
            .player_trades
            .physical_service(admitted.game_session_id)
    {
        return refused(RefusalReason::Busy);
    }
    // Record the original wire and fence before the writer can issue COMMIT.
    // A direct in-process call can have no transport reservation to remember.
    let ingress = &owner.states.command_ingress;
    if remember && ingress.remember_use_wire(command, intent).is_some() {
        ingress.set_use_receipt(command, Some(UseReceipt::Forge(fence)));
    }
    match owner
        .root
        .execute_item_forge(
            &permit,
            owner.character,
            owner.holder,
            fence,
            command,
            request,
            resolved_items,
            native,
            &super::item_ref_admission::NativeItemWeights(native).for_admission(owner),
        )
        .await
    {
        Ok(result) => Ok(Some(result_bytes(admitted, result))),
        Err(ForgeDustLimitError::Unavailable(
            DurabilityError::CommitOutcomeUnknown,
        )) => {
            // The receipt reader serializes with the writer on the occurrence.
            // Release the spell lane before waiting for the receipt holder.
            drop(permit);
            let key = ReceiptKey { command, command_type: COMMAND_TYPE_ITEM_FORGE, payload: intent };
            // A failed read or missing evidence leaves the outcome unknown: disconnect.
            match owner.root.recover_issued_item_forge(key, fence).await {
                Ok(Some(ForgeRecovery::Reply(result))) => Ok(Some(result_bytes(admitted, result))),
                Ok(Some(ForgeRecovery::Prepared)) => Err(ReservationPrepared),
                Ok(None) | Err(_) => Ok(None),
            }
        }
        Err(error) => refused(domain_refusal(&error)),
    }
}

pub(super) async fn recover_pending(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: &AdmittedSession,
) -> Option<()> {
    let ingress = &owner.states.command_ingress;
    let Some((command, wire, UseReceipt::Forge(fence))) =
        ingress.pending_use_receipt(lost.game_session_id, lost.item_fence)?
    else {
        return Some(());
    };
    let request = Request::decode(&wire)?;
    let bytes = if request.operation == Operation::QueryHistory {
        // History is read-only. A lost reply can be retried without an effect.
        refusal_detail(lost, RefusalReason::Busy).unwrap_or_default()
    } else {
        let key = ReceiptKey { command, command_type: COMMAND_TYPE_ITEM_FORGE, payload: &wire };
        match owner.root.recover_issued_item_forge(key, fence).await.ok()? {
            Some(ForgeRecovery::Reply(reply)) => result_bytes(lost, reply),
            // The owner serialized with the effect transaction and proved that
            // only preparation committed. A new ordinal can finish this occurrence.
            Some(ForgeRecovery::Prepared) | None => {
                refusal_detail(lost, RefusalReason::Busy).unwrap_or_default()
            }
        }
    };
    ingress.complete_reconciled(command, is_refused(&bytes), &bytes)
}

pub(super) fn is_refused(bytes: &[u8]) -> bool {
    bytes.is_empty() || RefusalReason::decode(bytes).is_some()
}

fn domain_refusal(error: &ForgeDustLimitError) -> RefusalReason {
    match error {
        ForgeDustLimitError::InsufficientDust => RefusalReason::InsufficientDust,
        ForgeDustLimitError::MaximumLimitReached => RefusalReason::MaximumDustLimit,
        ForgeDustLimitError::StageChanged => RefusalReason::DustLimitChanged,
        ForgeDustLimitError::CapacityExceeded => RefusalReason::CapacityExhausted,
        ForgeDustLimitError::Unavailable(_) => RefusalReason::Busy,
        ForgeDustLimitError::InvalidInput | ForgeDustLimitError::ConflictingOccurrence => {
            RefusalReason::InvalidRequest
        }
        ForgeDustLimitError::AuthorityRejected | ForgeDustLimitError::MissingActiveContent => {
            RefusalReason::SessionStale
        }
    }
}

pub(super) fn offered(
    base: &[super::capabilities::OfferedCapability],
    available: bool,
) -> Vec<super::capabilities::OfferedCapability> {
    // Capability 152 remains bundle-world only. Availability may remove an offer, never add
    // it to the production fallback or an Item-view offer that does not contain it.
    base.iter()
        .copied()
        .filter(|capability| available || capability.id != CAPABILITY_ITEM_FORGE_V1)
        .collect()
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_forge_tests.rs"]
mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_forge_contract_tests.rs"]
mod contract_tests;
