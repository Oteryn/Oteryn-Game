use super::ComposedFreshAdmission;
use super::container_view::ContainerObservation;
use super::item_ref_admission::{definition_ref, generation_item_facts, pinned_index};
use super::item_view::{ItemKey, ViewItem, appearance_of};
use crate::durability::item_loop_move::{MailInboxRead, MailInboxView};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::container_tree::MAX_CONTAINER_VIEW_ENTRIES;
use std::num::NonZeroU32;

pub(super) async fn at_locker(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
) -> bool {
    let mut runtime = owner.runtime.lock().await;
    runtime
        .player_control_facts(actor, fence.game_session_id)
        .is_ok_and(|facts| facts.control_loss.is_none())
        && super::bundle_map_position(&mut runtime, owner.movement_cells(), actor)
            .as_ref()
            .and_then(super::depot::locker)
            .is_some()
}

// The caller holds the Channel lane. As with other observations, nothing in
// the response substitutes for revalidating residency and custody at a write.
pub(super) async fn observe(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    requested: MailInboxRead,
) -> Option<ContainerObservation> {
    if !at_locker(owner, actor, fence).await {
        return None;
    }
    let index = pinned_index(&*owner.runtime.lock().await, owner.active_generation)?;
    let native = owner.active_generation?.native_gameplay()?;
    let view = owner
        .root
        .read_locker_mail(owner.character, owner.holder, fence, requested)
        .await
        .ok()??;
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
        MailInboxView::Letter(..) => return None,
    };
    Some(ContainerObservation::Container {
        parent,
        capacity,
        entries,
    })
}
