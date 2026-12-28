//! Part of `gameplay_transport::inbox_container`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::item_loop_move::{MailInboxRead, MailInboxView};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::container_view::ContainerObservation;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::{
    ItemKey, ViewItem, appearance_of,
};
use oteryn_gameplay_items::item_ref_admission::{definition_ref, generation_item_facts};
use oteryn_protocol_oteryn::container_tree::MAX_CONTAINER_VIEW_ENTRIES;
use std::num::NonZeroU32;

pub async fn at_locker(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
) -> bool {
    locker_reach(owner, actor, fence).await == Some(true)
}

pub async fn locker_reach(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
) -> Option<bool> {
    let mut runtime = owner.runtime.lock().await;
    let facts = runtime
        .player_control_facts(actor, fence.game_session_id)
        .ok()?;
    if facts.control_loss.is_some() {
        return None;
    }
    let position = oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, owner.movement_cells(), actor)?;
    Some(oteryn_gameplay_dispatch_core::gameplay_transport::depot::locker(&position).is_some())
}

// The caller holds the Channel lane. As with other observations, nothing in
// the response substitutes for revalidating residency and custody at a write.
pub async fn observe(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    requested: MailInboxRead,
) -> Option<ContainerObservation> {
    if !locker_reach(owner, actor, fence).await? {
        return Some(ContainerObservation::TooFar);
    }
    let index = pinned_index(&*owner.runtime.lock().await, owner.active_generation)?;
    let native = owner.active_generation?.native_gameplay()?;
    let checkout = crate::durability::CheckoutResult::classify(
        owner
            .root
            .read_locker_mail(owner.character, owner.holder, fence, requested)
            .await,
    );
    let Some(view) = oteryn_gameplay_dispatch_core::gameplay_transport::flag_lane_checkout(
        checkout.checkout_outcome(),
    )?
    else {
        return Some(ContainerObservation::Gone);
    };
    let item = |entry: &crate::durability::item_transfer::InventoryItem, sub_type| {
        Some(ViewItem {
            appearance_id: appearance_of(&entry.definition),
            key: ItemKey::InboxEntry(entry.item_instance_id),
            item_definition_ref: definition_ref(index, &entry.definition)?,
            count: NonZeroU32::new(entry.quantity)?,
            sub_type,
        })
    };
    let (parent, capacity, entries) = match view {
        MailInboxView::Locker(items) => (
            None,
            u8::try_from(MAX_CONTAINER_VIEW_ENTRIES).ok()?,
            items
                .iter()
                .map(|entry| item(entry, 0))
                .collect::<Option<Vec<_>>>()?,
        ),
        MailInboxView::Parcel(parcel) => {
            let capacity = generation_item_facts(native, &parcel.container.definition)
                .ok()?
                .container_capacity
                .and_then(|capacity| u8::try_from(capacity).ok())?
                .min(u8::try_from(MAX_CONTAINER_VIEW_ENTRIES).ok()?);
            let entries = parcel
                .entries
                .iter()
                .map(|entry| {
                    item(
                        &entry.item,
                        parcel
                            .fluids
                            .get(&entry.item.item_instance_id)
                            .copied()
                            .map_or(0, u32::from),
                    )
                })
                .collect::<Option<Vec<_>>>()?;
            (Some(ItemKey::Inbox), capacity, entries)
        }
        MailInboxView::Letter(..) => return Some(ContainerObservation::Gone),
    };
    Some(ContainerObservation::Container {
        carried: false,
        parent,
        capacity,
        entries,
    })
}
