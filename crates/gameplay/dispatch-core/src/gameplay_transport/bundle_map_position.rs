//! Core part of `gameplay_transport::bundle_map_position`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::NativeEntryMovementCells;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::map::boot::BundleCollisionIndexExt;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;

/// What domain 17 needs from the Channel runtime: the bundle map, the actor's native position
/// and the content generation. It is read under the runtime lock; the view update that composes
/// and encodes the window runs after the lock is released (§1.4).
pub struct BundleMapPosition<'a> {
    pub map: &'a crate::map::boot::BundleMap,
    pub at: ActorPosition,
    pub content_generation: [u8; 32],
}

/// The bundle map and `actor`'s current native position in `runtime`; `None` on a fixture World
/// or when the actor has no current position.
pub fn bundle_map_position<'a>(
    runtime: &mut ChannelRuntimeV1,
    movement_cells: &'a NativeEntryMovementCells,
    actor: ExactActorRef,
) -> Option<BundleMapPosition<'a>> {
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        movement_cells.index()
    else {
        return None;
    };
    let snapshot = runtime.borrow_movement_position().read(actor).ok()?;
    if snapshot.context() != runtime.pinned_movement_context() {
        return None;
    }
    let position = snapshot.position();
    Some(BundleMapPosition {
        map: index.map(),
        at: ActorPosition {
            x: position.x,
            y: position.y,
            floor: position.floor.checked_neg()?,
        },
        content_generation: runtime.content_pin().client_artifact_digest(),
    })
}
