//! Exaltation Forge composition: authenticated command, retained receipt, then native mutation.
use super::{
    ComposedFreshAdmission,
    connection::AdmittedSession,
    item_view::{ItemKey, SessionItemView},
};
use crate::durability::character_forge_dust::{ForgeDustLimitError, ForgeResolvedItems};
use crate::foundation::{CommandId, CommandRef};
use oteryn_protocol_oteryn::{
    item_forge::{CAPABILITY_ITEM_FORGE_V1, Operation, RefusalReason, Request},
    refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1,
};

pub(super) fn refusal_detail(admitted: &AdmittedSession, reason: RefusalReason) -> Option<Vec<u8>> {
    admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_REFUSAL_DETAIL_V1)
        .then(|| reason.encode().to_vec())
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
        Ok(value) => serde_json::to_vec(&value).ok(),
        Err(ForgeDustLimitError::Unavailable(_)) => {
            refusal_detail(&admitted, RefusalReason::Uncertain)
        }
        Err(_) => refused(RefusalReason::SessionStale),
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
    let (Some(fence), Some(actor), Ok(id)) = (
        admitted.item_fence,
        admitted.runtime_actor,
        CommandId::new(command_id),
    ) else {
        return refused(RefusalReason::SessionStale);
    };
    if !request.is_canonical()
        || !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_ITEM_FORGE_V1)
        || fence.game_session_id != admitted.game_session_id
        || fence.connection_generation.get() != admitted.continuity.connection_generation
    {
        return refused(RefusalReason::InvalidRequest);
    }
    // The item mutation lane precedes Channel and database locks.
    let Some(permit) = owner.spell_lane_permit().await else {
        return refusal_detail(&admitted, RefusalReason::Busy);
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
    let command = CommandRef::new(admitted.game_session_id, id);
    // A consumed item, changed content, new trade or cooldown must not change a retained reply.
    // The read independently proves current session, lease, scope and node authority.
    match owner
        .root
        .read_item_forge_reply(owner.character, owner.holder, fence, command, request)
        .await
    {
        Ok(Some(result)) => return serde_json::to_vec(&result).ok(),
        Ok(None) => {}
        Err(ForgeDustLimitError::Unavailable(_)) => {
            return refusal_detail(&admitted, RefusalReason::Uncertain);
        }
        Err(_) => return refused(RefusalReason::SessionStale),
    }
    // Resolve only after receipt lookup. A reconnect has new handles, and a
    // consumed source no longer has a live handle, but both must still replay.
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
    if request.operation != Operation::QueryHistory
        && owner.states.spell_states.lock().await.is_dead(actor)
    {
        return refused(RefusalReason::CharacterDead);
    }
    let native = {
        let runtime = owner.runtime.lock().await;
        if !runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
            || super::item_ref_admission::pinned_index(&runtime, owner.active_generation).is_none()
        {
            return refused(RefusalReason::ControlUnavailable);
        }
        let Some(native) = owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
        else {
            return refusal_detail(&admitted, RefusalReason::CapabilityUnavailable);
        };
        native
    };
    // The service resolves coins and cores internally, so it cannot consume an offered trade item.
    if request.operation.changes_inventory()
        && !owner
            .states
            .player_trades
            .physical_service(admitted.game_session_id)
    {
        return refused(RefusalReason::Busy);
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
        Ok(result) => serde_json::to_vec(&result).ok(),
        Err(ForgeDustLimitError::Unavailable(_)) => {
            let uncertain = refusal_detail(&admitted, RefusalReason::Uncertain)?;
            // Release the mutation lane before waiting for the replacement holder.
            // The receipt read re-proves authority for the original occurrence.
            drop(permit);
            if owner.root.await_ready().await.is_err() {
                return Some(uncertain);
            }
            match owner
                .root
                .read_item_forge_reply(owner.character, owner.holder, fence, command, request)
                .await
            {
                Ok(Some(result)) => serde_json::to_vec(&result).ok(),
                _ => Some(uncertain),
            }
        }
        Err(ForgeDustLimitError::InsufficientDust) => refused(RefusalReason::InsufficientDust),
        Err(ForgeDustLimitError::MaximumLimitReached) => refused(RefusalReason::MaximumDustLimit),
        Err(ForgeDustLimitError::StageChanged) => refused(RefusalReason::DustLimitChanged),
        Err(ForgeDustLimitError::CapacityExceeded) => refused(RefusalReason::Busy),
        Err(ForgeDustLimitError::InvalidInput | ForgeDustLimitError::ConflictingOccurrence) => {
            refused(RefusalReason::InvalidRequest)
        }
        Err(ForgeDustLimitError::AuthorityRejected | ForgeDustLimitError::MissingActiveContent) => {
            refused(RefusalReason::SessionStale)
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
