//! Premium scroll (Item 14758): the texts of its use and the publisher that brings the burnt
//! scrolls to Platform and gives refused ones back
//! (`docs/contracts/OTERYN_GAME_PREMIUM_SCROLL_GRANT_V1.md`). Donor Crystal
//! `data/scripts/actions/items/premium_scroll.lua`.
pub use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::premium_scroll::{run_premium_scroll_grants};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::premium_scroll::publish;
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::premium_scroll::{ACTIVATED, answer};
