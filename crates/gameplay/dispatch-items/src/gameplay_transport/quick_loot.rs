//! QUICKLOOT-1: manual commands delegate to the existing durable item loop.

use crate::durability::item_loop_move::QuickLootInput;
use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::handle_table::ItemHandleTable;
use oteryn_protocol_oteryn::quick_loot as wire;

pub fn offer_filter_snapshot(
    base: &[OfferedCapability],
    available: bool,
) -> Vec<OfferedCapability> {
    let id = wire::CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1;
    let mut offers: Vec<_> = base
        .iter()
        .copied()
        .filter(|offer| offer.id != id)
        .collect();
    if available
        && offers
            .iter()
            .any(|offer| offer.id == wire::CAPABILITY_QUICK_LOOT_V1)
    {
        let position = offers.partition_point(|offer| offer.id < id);
        offers.insert(
            position,
            OfferedCapability {
                id,
                requires: &[wire::CAPABILITY_QUICK_LOOT_V1],
            },
        );
    }
    offers
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static QUICK_LOOT_LOST_ACK: ();
}

/// The corpse that a Click is for, or an item in it. `None` for a command on all near bodies.
pub fn clicked_corpse(
    input: &QuickLootInput<'_>,
    command_type: u32,
    table: Option<&ItemHandleTable>,
    bound_corpse: impl FnOnce([u8; 16]) -> Option<[u8; 16]>,
) -> Option<[u8; 16]> {
    let request = match input {
        QuickLootInput::Legacy(request) | QuickLootInput::LegacyWire(request, _) => *request,
        QuickLootInput::Managed { request, .. } => (*request)?,
    };
    if request.action != wire::QuickLootAction::Click {
        return None;
    }
    if command_type == wire::COMMAND_TYPE_QUICK_LOOT_V2 {
        return resolve_targets(table, request, bound_corpse)?.corpse;
    }
    let identity = request.corpse?;
    Some(bound_corpse(identity).unwrap_or(identity))
}

pub fn resolve_targets(
    table: Option<&ItemHandleTable>,
    mut request: wire::QuickLootRequest,
    bound_corpse: impl FnOnce([u8; 16]) -> Option<[u8; 16]>,
) -> Option<wire::QuickLootRequest> {
    if let Some(target) = request.corpse {
        let handle = wire::decode_target_handle(target)?;
        // A click inside the open corpse names the item; the durable owner finds its corpse root.
        request.corpse = Some(match table?.resolve_quick_loot_target(handle)? {
            ItemKey::Entity(identity) => bound_corpse(identity)?,
            // Durable Ground custody, reach and loot rights survive projection eviction.
            ItemKey::Instance(instance) => instance,
            _ => return None,
        });
    }
    if let Some(target) = request.recipient_id {
        let handle = wire::decode_target_handle(target)?;
        request.recipient_id = Some(table?.resolve_inventory(handle)?);
    }
    Some(request)
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STALL_QUICK_LOOT_COMMIT: std::cell::Cell<bool>;
}
