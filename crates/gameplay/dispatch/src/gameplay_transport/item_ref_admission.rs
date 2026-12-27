//! MAP-ITEM-REF-1 (ARCH-MAP-TRACK-PACKETS-V1 §1.6): the production fresh admission's capability 4
//! offer and its domain 9 read. Capability 4 is offered only once [`ITEM_VIEW_OFFERED`] is set and
//! only when the active generation pins a non-empty Item key set. Domain 9 names each durable backpack definition by that generation's
//! Item definition index, read only while the Channel content pin is the same generation; any
//! definition the index does not name fails closed.
//!
//! The index is read from the active generation rather than carried on `ChannelContentPin`:
//! `foundation` is also compiled into the durability integration tests without `content`.

use super::ComposedFreshAdmission;
use super::GameSessionId;
#[cfg(test)]
use super::capabilities::{
    ITEM_VIEW_OFFERED_CAPABILITIES, OfferedCapability, PRODUCTION_OFFERED_CAPABILITIES,
};
use super::connection::UseCommand;
use super::item_view::{InventoryItems, ItemKey, ItemTargetObservation, inventory_from_backpack};
#[cfg(test)]
use super::world_spatial::{ActorPosition, VisibleKind};
use crate::durability::CheckoutOutcome;
#[cfg(test)]
use crate::durability::item_transfer::ItemTransferError;
use crate::durability::item_transfer::ItemTransferOutcome;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::item_move::CorpsePickupError;
use std::num::NonZeroU32;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeInboxItemWeights;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::item_index;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::offered_capabilities;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::offered_capabilities_when;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, native_item_appearance, pinned_index,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_items::item_ref_admission::generation_inbox_item_facts;
pub(super) use oteryn_gameplay_items::item_ref_admission::{definition_ref, generation_item_facts};
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::item_ref_admission::{
    corpse_for_take, take_position,
};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_ref_admission::USE_INVENTORY_CHECKOUT_PROBE;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_ref_admission::CORPSE_PICKUP_LANE_BARRIER;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_ref_admission::{
    BEFORE_CARRIED_INVENTORY_READ, visible_corpses,
};
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_ref_admission::{
    bound_corpse_for_key, visible_corpses_near,
};

pub(super) async fn is_projected_non_container(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    definition: NonZeroU32,
) -> bool {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_ref_admission::is_projected_non_container(&admission.items(), definition).await
}

pub(super) async fn observe_item_target(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    target: ItemKey,
) -> Option<ItemTargetObservation> {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_ref_admission::observe_item_target(
        &admission.items(),
        actor,
        target,
    )
    .await
}

pub(super) async fn take_corpse_entry(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    corpse: ItemKey,
    entry: ItemKey,
) -> Result<ItemTransferOutcome, CorpsePickupError> {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_ref_admission::take_corpse_entry(
        &admission.items(),
        actor,
        command,
        corpse,
        entry,
    )
    .await
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn read_use_inventory(
        &self,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        outside_lane: impl AsyncFnMut(bool) -> bool,
    ) -> Result<
        std::sync::Arc<crate::durability::item_use::ItemUseInventory>,
        crate::durability::item_use::ItemUseError,
    > {
        self.items().read_use_inventory(fence, outside_lane).await
    }
}

pub(super) async fn join_inventory_from_memory(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    admitted: super::connection::AdmittedSession,
    view: &super::item_view::SessionItemView,
) -> Option<InventoryItems> {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_ref_admission::join_inventory_from_memory(&admission.items(), actor, admitted, view).await
}

/// The newly admitted Channel carries an exact item fence. Use it for the
/// single-transaction snapshot; House and activity use their existing owners.
pub(super) async fn observe_join_inventory(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    admitted: super::connection::AdmittedSession,
    view: &super::item_view::SessionItemView,
) -> Option<InventoryItems> {
    use super::connection::AdmissionRefusal::{Rejected, Unavailable};
    let session = admitted.game_session_id;
    let fallback = || super::item_move::observe_inventory(admission, actor, session, view);
    let Some(fence) = admitted.item_fence else {
        return fallback().await;
    };
    if fence.game_session_id != session
        || fence.connection_generation.get() != admitted.continuity.connection_generation
    {
        #[cfg(test)]
        eprintln!("JOIN_INVENTORY refused: stale fence session or connection");
        return None;
    }
    if !matches!(
        fence.runtime_scope,
        crate::foundation::RuntimeScopeRefV1::Channel { .. }
    ) {
        return fallback().await;
    }
    let digest = {
        let runtime = admission
            .root
            .without_holder_reservation(admission.runtime.lock())
            .await;
        if runtime.house_player_for_session(session).ok()?.is_some() {
            drop(runtime);
            return fallback().await;
        }
        if runtime.player_control_facts(actor, session).is_err()
            || runtime.binding().runtime_scope() != fence.runtime_scope
            || runtime.binding().scope_generation() != fence.scope_ownership_generation
        {
            #[cfg(test)]
            eprintln!("JOIN_INVENTORY refused: runtime control or scope");
            return None;
        }
        pinned_index(&runtime, admission.active_generation)?;
        let digest = runtime.content_pin().server_artifact_digest();
        if view.equip_drop()
            && admission
                .active_generation?
                .native_gameplay()?
                .source_digest()
                != digest
        {
            #[cfg(test)]
            eprintln!("JOIN_INVENTORY refused: equip-drop source digest");
            return None;
        }
        digest
    };
    let (carried, equipment) = super::AdmissionRetryBudget::for_command(admission.root)
        .retry_unavailable(async || {
            // The picture of a joined session takes no lock and waits for no writer. Only the
            // layout of an old death needs the read that repairs it.
            let observed = admission
                .root
                .observe_carried_view(
                    admission.character,
                    admission.holder,
                    fence,
                    view.equip_drop().then_some(digest),
                )
                .await;
            match observed {
                Ok(Some(snapshot)) => return Ok(snapshot),
                Ok(None) => {}
                Err(crate::durability::item_use::ItemUseError::Unavailable(error)) => {
                    if super::transient_preparation(&error) {
                        return Err(Unavailable);
                    }
                    super::report_checkout_failure(&error);
                    return Err(Rejected);
                }
                Err(_) => return Err(Rejected),
            }
            match admission
                .root
                .checkout_initial_carried_view(
                    admission.character,
                    admission.holder,
                    fence,
                    view.equip_drop().then_some(digest),
                )
                .await
                .checkout_outcome()
            {
                CheckoutOutcome::Acquired(snapshot) => Ok(snapshot),
                CheckoutOutcome::Busy(_) => Err(Unavailable),
                CheckoutOutcome::Failed(
                    crate::durability::item_use::ItemUseError::Unavailable(error),
                ) if error.is_holder_unavailable() => Err(Unavailable),
                CheckoutOutcome::Failed(error) => {
                    #[cfg(test)]
                    eprintln!("JOIN_INVENTORY refused: checkout {error:?}");
                    if let crate::durability::item_use::ItemUseError::Unavailable(error) = &error {
                        super::report_checkout_failure(error);
                    }
                    Err(Rejected)
                }
            }
        })
        .await
        .ok()?;
    #[cfg(test)]
    eprintln!("JOIN_INVENTORY checkout acquired");
    let index = {
        let runtime = admission.runtime.lock().await;
        pinned_index(&runtime, admission.active_generation)?
    };
    let backpack = carried.into_backpack();
    let mut inventory = inventory_from_backpack(backpack.as_ref(), |definition| {
        definition_ref(index, definition)
    })?;
    #[cfg(test)]
    eprintln!("JOIN_INVENTORY backpack projected");
    if let Some(equipment) = equipment {
        inventory.equipment = super::equipment_move::equipment_view(admission, equipment).await?;
        #[cfg(test)]
        eprintln!("JOIN_INVENTORY equipment projected");
        if inventory.equipment.iter().any(|(_, worn)| {
            inventory
                .main_backpack
                .iter()
                .chain(&inventory.entries)
                .any(|entry| entry.key == worn.key)
        }) {
            return None;
        }
    }
    Some(inventory)
}

pub(super) async fn observe_character_inventory(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    game_session_id: GameSessionId,
) -> Option<InventoryItems> {
    oteryn_gameplay_dispatch_items::gameplay_transport::item_ref_admission::observe_character_inventory(&admission.items(), game_session_id).await
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_ref_admission_tests.rs"]
mod tests;
