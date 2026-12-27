//! MAP-WIRE-2: the server side of domain 17 `WORLD_MAP_VIEW` (MAP-WIRE-1 contract §2-§4) for one
//! GameSession.
//!
//! - **Plan.** [`plan`] composes every tile of the window ([`crate::map::view`]), resolves
//!   `first_visible_floor` from the full composed stacks, cuts each stack and ranks the
//!   handle-bearing entries that are sent: the first `MAPW-RL-04` carry handles, the rest are
//!   `display_only`.
//! - **Snapshot or delta.** [`SessionMapView`] keeps the tiles it last sent. Each update plans the
//!   whole window again and sends every tile whose wire form changed, including a handle that a
//!   budget rerank gave or took, and clears every tile still in view that became empty. A step
//!   whose changes exceed `MAPW-RL-03`, a floor change, a teleport and a change of
//!   `(content_generation, bundle_digest, reset_epoch)` send a snapshot instead. A step with no
//!   changed tile sends the origin alone, and a changed `first_visible_floor` alone sends only
//!   the header.
//! - **Handles.** The handle-bearing entries within the budget are the session handle table's
//!   map view ([`SessionItemView::map_view`](super::item_view::SessionItemView::map_view)); an entry
//!   that leaves it loses its handle. A base handle is bound to `(bundle_digest, placement_key,
//!   reset_epoch)`.
//! - **Targets.** [`resolve_map_target`] resolves the 40-byte `WorldObjectTargetV1` of a
//!   `base_ordinal` entry (contract §4) and [`resolve_map_handle`] a handle-bearing entry. Command
//!   9 from a base-entry handle is `ITEM_MOVE_OUTCOME_NOT_SUPPORTED` until MAP-PICKUP-1
//!   ([`move_source_outcome`]).
//! - **Domain 1.** With capability 18, Ground items and corpses are carried only in map tiles
//!   ([`carried_in_domain_1`]).
//!
//! MAP-CUTOVER-1b: a bundle World offers capability 18 and its sessions plan their window over
//! the Channel's map view ([`crate::map::boot::BundleMap`]); a fixture World never offers it.
//! The registry entry stays `offered: false`. Map targets and handles have no consumer before
//! MAP-PICKUP-1.

#![cfg_attr(not(test), allow(dead_code))]

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::HouseBaseMapEntry;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::house;

#[cfg(test)]
#[allow(unused_imports)]
use super::item_view::{
    ItemKey, ItemViewDelta, ItemViewError, ItemViewSnapshotDomain, SessionItemView,
};
#[cfg(test)]
#[allow(unused_imports)]
use super::world_spatial::{ActorPosition, EntityKind};
#[cfg(test)]
#[allow(unused_imports)]
use crate::map::overlay::{ChannelOverlay, TilePos};
#[cfg(test)]
#[allow(unused_imports)]
use crate::map::view::{self, EntrySource, MapFacts, RoofFacts};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_world::map_view_diff::{Planned, SentView, encode};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::world_map::{
    DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1, MAX_MAP_VIEW_HANDLES, MapOrigin, MapTile, MapViewHeader,
    SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1, STATE_DOMAIN_WORLD_MAP_VIEW,
};
#[cfg(test)]
use oteryn_protocol_oteryn::world_map::{
    MAX_DELTA_ENTRIES, WorldMapViewDelta, in_window, tile_order,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::world_object::UseDisposition;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapHandleTarget;
#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_handle;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{
    MapTargetRefusal, MapViewSource, resolve_map_target,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "world_map_tests.rs"]
mod tests;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
pub(super) use tests::external_container_map;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::HouseMapEntry;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{
    MapUpdate, MapViewError, SessionMapView,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{
    Slot, advance, plan_with, position,
};
#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{
    carried_in_domain_1, move_source_outcome, plan,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "world_map_real_tests.rs"]
mod real_tests;
