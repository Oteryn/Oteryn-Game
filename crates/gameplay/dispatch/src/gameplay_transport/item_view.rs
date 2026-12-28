//! ITEM-VIEW-1b: the server side of ITEM-MOVE-WIRE-0 §4 for one GameSession.
//!
//! - **Handles (§4.1).** Every item a session sees carries a handle from one counter per
//!   `GameSessionId`: monotonic, never reused. A handle is live while its item is in at least one
//!   of the session's views (domain 1 objects, domain 9, domain 11); when it leaves every view the
//!   entry is dropped, and an item that returns gets a new handle. Live handles are bounded by
//!   `ITEMV0-RL-03`. A handle is only a number from the counter: it never exposes an
//!   ItemInstanceId, placement key or row, which stay in the server-internal [`ItemKey`].
//! - **Views and revisions (§4.2).** Domain 9 shows the main backpack slot and its direct entries
//!   from `read_character_backpack`; domain 11 the one open corpse. Each delta carries the whole
//!   view. Revisions are monotonic per GameSession: every snapshot is above any revision the
//!   session has seen, and a revision advances before its write, so one that may have reached the
//!   client is never reused.
//! - **Continuity.** [`ItemViewContinuity`] (the handle counter, the two high-water revisions and
//!   the open corpse) travels in the session continuity on reconnect and channel transfer. The
//!   table itself does not: the next snapshot reissues fresh handles from the carried counter,
//!   and every older handle resolves to `STALE`.
//! - **Opening (§4.3).** `USE` with an item target opens a corpse in reach and writes nothing;
//!   [`corpse_open`] decides reach and the closing triggers.
//! - **Container tree (BAGS-WIRE-1).** With capability 14 the table has a fourth view, the
//!   containers and entries of domain 14 ([`super::container_view`]), and its bound is
//!   `ITEMV0-RL-03-CONTAINER-TREE`. Domain 14 carries its own high-water revision.
//! - **Map view (MAP-WIRE-2).** With capability 18 the table has a fifth view, the handle-bearing
//!   entries of domain 17 within `MAPW-RL-04` ([`super::world_map`]), and its bound adds 1,024:
//!   `ITEMV0-RL-03-MAP-VIEW`.
//! - **Taking (ITEM-MOVE-1).** Command 9 takes an entry of the open corpse ([`super::item_move`]);
//!   after the commit the corpse's domain 11 delta and the domain 9 delta follow.
//! - **Equipment (EQUIP-WIRE-1).** With capability 12 domain 9 also shows the occupied equipment
//!   slots in ascending slot order, each item with its handle; without it domain 9 never carries
//!   equipment.

#![cfg_attr(not(test), allow(dead_code))]

#[path = "corpse_open.rs"]
pub mod corpse_open;
mod handle_table;

pub use handle_table::ItemHandleTable;
#[cfg(test)]
pub use handle_table::View;

#[cfg(test)]
use super::world_spatial::{
    ActorPosition, ENTITY_IDENTITY_BYTES, EntityDetail, WorldSpatialEntity,
};
#[cfg(test)]
use crate::durability::item_mint::TypedDefinitionRef;
#[cfg(test)]
use crate::durability::item_transfer::CharacterBackpack;
pub use corpse_open::{CloseTrigger, OpenDecision, UseItemTarget};
#[cfg(test)]
use oteryn_protocol_oteryn::item_view::{
    EquipmentSlot, ItemHandle, STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER,
};
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use oteryn_protocol_oteryn::{item_view::MAX_LIVE_ITEM_HANDLES, world_map::MAX_MAP_VIEW_HANDLES};
#[cfg(test)]
use std::num::NonZeroU32;
#[cfg(test)]
use tokio::time::Instant;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::{
    InventoryItems, ItemKey, ItemTargetObservation, ItemViewContinuity, ItemViewDelta,
    ItemViewError, ItemViewSnapshotDomain, SessionItemView, ViewItem, inventory_from_backpack,
};

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::appearance_of;

#[cfg(test)]
mod corpse_view_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_view_tests.rs"]
mod tests;
