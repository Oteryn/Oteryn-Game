//! BAGS-WIRE-1 (BAGS-0 §5): the server side of capability 14 `CONTAINER_TREE_V1` for one
//! connection.
//!
//! - **Views.** Domain 14 shows up to 16 open containers (`BAGS0-RL-03`), each with its direct
//!   entries and, when visible, its parent. Each delta carries every open view. Views live only on
//!   the connection: every admission, reconnect, resume and transfer starts with none.
//! - **Handles.** A view's container and entries take handles from the session's ITEM-VIEW-1b
//!   table ([`super::item_view`]) as its fourth view, under `ITEMV0-RL-03-CONTAINER-TREE`.
//! - **Command 21.** Opens a container in a new view or in place of an open one, closes a view,
//!   or goes up to the parent. A handle or view that no longer resolves, or a parent that is not
//!   visible, is `STALE`; the Channel owner's observation decides reach and what the item is.
//!   At most 10 view commands per second on a sliding window (`BAGS0-RL-04`): one over the rate
//!   is `REJECTED` with an empty payload before decoding. The window ([`ViewCommandWindow`]) is
//!   per GameSession: it travels in the session continuity across reconnect, resume and transfer.
//! - **`USE`.** With the capability, `USE` on a container handle opens it in a new view; a corpse
//!   stays a domain 11 view at depth 1.
//!
//! - **Refresh (ITEM-LOOP-1, BAGS-USE-1).** After a committed move or USE every open view shows its
//!   container's current observation; a view whose container left carried custody or Ground
//!   reach closes.
//!
//! Nothing here writes: moving an item in the tree is the item loop (`durability::item_loop_move`,
//! BAGS-1).

#[cfg(test)]
use super::item_view::{
    ItemHandleTable, ItemKey, ItemViewDelta, ItemViewError, SessionItemView, ViewItem,
};
#[cfg(test)]
use oteryn_protocol_oteryn::browse_field::BrowseFieldIntent;
#[cfg(test)]
use oteryn_protocol_oteryn::container_tree::{
    ContainerSeek, ContainerView, ContainerViewIntent, ContainerViewOutcome, ContainerViews,
    MAX_CONTAINER_VIEWS,
};
#[cfg(test)]
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
#[cfg(test)]
use tokio::time::{Duration, Instant};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::container_view::ContainerObservation;
#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::container_view::{
    MAX_VIEW_COMMANDS_PER_WINDOW, VIEW_COMMAND_WINDOW, ViewCommandWindow,
};
pub use oteryn_gameplay_dispatch_items::gameplay_transport::container_view::{
    ContainerPlan, ContainerViewState, PendingOpen,
};

pub(super) mod browse_cache;
pub(super) mod browse_projection;
pub(super) mod browse_rules;
pub(super) mod refresh;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "container_view_tests.rs"]
mod tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "container_view/browse_tests.rs"]
mod browse_tests;
