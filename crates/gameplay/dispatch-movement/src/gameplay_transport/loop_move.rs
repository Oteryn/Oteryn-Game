//! ITEM-LOOP-1 (CP D1438): the production item loop of command 9 and its views.
//!
//! - **Moves.** [`move_loop_item`] decides the Channel half of one [`LoopMove`] under the spell
//!   lane and the runtime lock: a living actor with no pending spell commit, the Channel content
//!   pin of the active generation and, for a bundle World, the actor's native position. A pickup
//!   names the Ground cell the map view shows the item on and must be in reach (Chebyshev
//!   distance <= 1 on the actor's floor), as must a drop's cell, which must also be a base tile.
//!   The loop owner (`durability::item_loop_move`) decides the rest in one transaction.
//! - **Ground view.** The loop Ground items of the Channel are read from the item owner into a
//!   [`LoopGroundCache`], which every committed drop or pickup invalidates; the map view
//!   (domain 17) shows them over the bundle map, each with its definition's facts. An item whose
//!   `map_revision` is not the bundle's, or whose definition the pinned index does not name, is
//!   not shown. A failed durable read fails the first map view of a session closed. While
//!   [`live_ground`] keeps the Ground read in the background, a live poll shows what memory has.
//! - **Containers (capability 14).** [`observe_container`] reads carried containers and proven
//!   Ground container trees within one tile on the actor's floor, under the Channel lane.

mod capture_pickup;
pub mod dreamer_ring;
pub mod elemental_arrival;
pub mod floor_assembly;
mod fuse_push;
pub mod ground_add;
pub mod ground_teleport;
mod house_container;
pub mod live_ground;
#[cfg(any(test, feature = "test-support"))]
pub use house_container::{HOUSE_MOVE_COMMIT_FAULT, HouseMoveCommitFault};
#[path = "loop_map_pickup.rs"]
pub mod map_pickup;
mod map_sources;
mod parchment;
pub mod seed_drop;

use super::connection::UseCommand;
use super::container_view::ContainerObservation;
use super::host::{MovementHost, MovementOwner, native_for_move};
use super::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use super::item_ref_admission::{NativeItemWeights, definition_ref, pinned_index};
use super::item_use::from_memory::Remembered;
use super::item_view::{ItemKey, ViewItem};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::durability::item_loop_move::{
    ItemLoopContent, LoopDestination, LoopGround, LoopGroundItem, LoopMoveRequest,
};
use crate::durability::item_loop_move::{LoopMoveRefusal, LoopMoveReplay};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef};
use crate::map::WorldBase;
#[cfg(test)]
#[allow(unused_imports)]
use crate::map::overlay::AddedItem;
use crate::map::overlay::{ChannelOverlay, TilePos, map_revision};
use crate::map::view::{self, EntryFacts, MapFacts};
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::Corpses;
use oteryn_gameplay_items::item_ref_admission::generation_item_facts;
use oteryn_protocol_oteryn::container_tree::MAX_CONTAINER_VIEW_ENTRIES;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::sync::Arc;

use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::{
    CaskCollisionPin, GroundPin, ground_cell, sha256_revision,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::{
    LaneGroundError, SourceRelocationControlLost, retryable_move_error,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::{
    LoopGroundCache, LoopGroundFacts, LoopGroundOverlay,
};

/// Cancellation after a COMMIT must also discard any pre-commit map projection.
pub struct GroundChange<'a>(pub Option<&'a LoopGroundCache>);
impl Drop for GroundChange<'_> {
    fn drop(&mut self) {
        if let Some(cache) = self.0 {
            cache.invalidate();
        }
    }
}

/// [`projection_read`] for a player's view: background passes yield the holder to it while it
/// waits, as they do for every other foreground owner.
pub async fn foreground_projection_read<T, E, F, Fut>(
    root: &crate::durability::DurabilityRoot,
    read: F,
    busy: impl Fn(&E) -> Option<super::HolderBusy>,
) -> Option<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    let _foreground = root.foreground_demand().ok();
    projection_read(read, busy).await
}

/// A view may overlap the same connection's inventory refresh on the bounded
/// durability holder. Retry only that temporary resource refusal, within one
/// deadline; stored-state and authority errors still close the view.
pub async fn projection_read<T, E, F, Fut>(
    mut read: F,
    busy: impl Fn(&E) -> Option<super::HolderBusy>,
) -> Option<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, E>>,
{
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match read().await {
                Ok(value) => return Some(value),
                Err(error) => {
                    let busy = busy(&error)?;
                    if crate::durability::holder_wait_forbidden() || super::holder_wait_guarded() {
                        super::flag_busy(busy);
                        return None;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            }
        }
    })
    .await
    .ok()
    .flatten()
}

include!("loop_move/ground_projection.rs");
include!("loop_move/item_movement.rs");
include!("loop_move/movement_support.rs");
include!("loop_move/container_observation.rs");
