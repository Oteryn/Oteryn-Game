//! FND-02 optional capability negotiation (CAP-NEG-1, ARCH-BATCH-ITEM-EQUIP-PACKETS §1.9).
//!
//! The server offers the registry's `offered: true` capabilities. Fresh admission selects the
//! client's supported capabilities that the server offers and whose `requires` are all selected;
//! an unknown supported ID is ignored, never selected. The selection is kept per GameSession in
//! its continuity: a resume or channel transfer keeps it unchanged and never widens it, and a
//! resume whose supported set lacks a selected capability is refused as resume-unavailable, so the
//! client falls back to fresh admission. Dispatch and domain emission read the selection: a
//! command or domain whose capability is not selected stays refused or unsent. A core domain that
//! a selected capability supersedes stays unsent too ([`SUPERSEDED`]).

/// LOOK-2: capability 28, offered on a bundle World and dispatched by
/// the connection.
pub use oteryn_protocol_oteryn::capability_tables::CAPABILITY_ITEM_LOOK_V1;
#[cfg(test)]
pub use oteryn_protocol_oteryn::capability_tables::COMMAND_TYPE_ITEM_LOOK_INTENT;
#[cfg(test)]
use oteryn_protocol_oteryn::capability_tables::{GATED, SUPERSEDED};

/// The command refusal extension follows the legacy refusal carrier in the composed offer.
pub(super) fn with_command_refusal_detail(
    mut offered: Vec<OfferedCapability>,
) -> Vec<OfferedCapability> {
    use oteryn_protocol_oteryn::refusal_detail::{
        CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_COMMAND_REFUSAL_DETAIL_V1_REQUIRES,
        CAPABILITY_REFUSAL_DETAIL_V1,
    };
    let parent = offered
        .binary_search_by_key(&CAPABILITY_REFUSAL_DETAIL_V1, |capability| capability.id)
        .is_ok();
    match offered.binary_search_by_key(&CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, |capability| {
        capability.id
    }) {
        Err(at) if parent => offered.insert(
            at,
            OfferedCapability {
                id: CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
                requires: CAPABILITY_COMMAND_REFUSAL_DETAIL_V1_REQUIRES,
            },
        ),
        Ok(at) if !parent => {
            offered.remove(at);
        }
        _ => {}
    }
    offered
}

const _: () = {
    assert!(BUNDLE_WORLD_OFFERED_CAPABILITIES.len() <= SELECTED_CAPACITY);
    assert!(SELECTED_CAPACITY < oteryn_protocol_oteryn::MAX_CAPABILITY_COUNT);
};

const _: () = {
    let mut index = 0;
    while index < BUNDLE_WORLD_OFFERED_CAPABILITIES.len() {
        assert!((BUNDLE_WORLD_OFFERED_CAPABILITIES[index].id as usize) < SELECTABLE_IDS);
        index += 1;
    }
    let mut index = 0;
    while index < PRODUCTION_OFFERED_CAPABILITIES.len() {
        assert!((PRODUCTION_OFFERED_CAPABILITIES[index].id as usize) < SELECTABLE_IDS);
        index += 1;
    }
};

#[cfg(test)]
#[path = "capabilities_tests.rs"]
mod tests;

#[cfg(test)]
pub(super) use tests::{RUNE_USE_OFFERED, command as test_command};

use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::SELECTABLE_IDS;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::offers;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, OfferedCapability, PRODUCTION_OFFERED_CAPABILITIES,
    SELECTED_CAPACITY, SelectedCapabilities, with_weather_offer,
};
#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::{
    ITEM_VIEW_OFFERED_CAPABILITIES, WORLD_WEATHER,
};

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::BUNDLE_WORLD_UNTIMED_OFFERED_CAPABILITIES;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::retain_receipt_offer;
