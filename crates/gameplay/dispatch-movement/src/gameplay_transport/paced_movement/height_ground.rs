//! Read the current scoped Ground root entries, never nested items or stack units.
use crate::content::{LogicalCell, npc_catalogue::walk_terrain::has_height};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::loop_move::LoopGroundOverlay;
use crate::map::{
    floor::CellBlocker,
    overlay::{AddedItem, TilePos},
};
use std::sync::Arc;

pub(super) struct WithHeight<'a> {
    pub inner: &'a dyn CellBlocker,
    pub ground: Option<Arc<LoopGroundOverlay>>,
}

impl CellBlocker for WithHeight<'_> {
    fn permits_party_walkthrough(
        &self,
        runtime: &ChannelRuntimeV1,
        mover: (ExactActorRef, GameSessionId),
        occupant: (ExactActorRef, GameSessionId),
    ) -> bool {
        self.inner
            .permits_party_walkthrough(runtime, mover, occupant)
    }
    fn ground_height(&self, pos: TilePos) -> usize {
        let Some(ground) = self.ground.as_ref() else {
            return 0;
        };
        let Some(tile) = ground.overlay().tile(pos) else {
            return 0;
        };
        tile.added()
            .iter()
            .filter(|entry| {
                let AddedItem::Ground(item) = entry.item() else {
                    return false;
                };
                ground
                    .appearance(item.item_instance_id)
                    .and_then(has_height)
                    == Some(true)
            })
            .take(3)
            .count()
    }
    fn blocks(&self, cell: LogicalCell) -> bool {
        self.inner.blocks(cell)
    }
    fn permits_house_door(&self, cell: LogicalCell) -> bool {
        self.inner.permits_house_door(cell)
    }
    fn releases_static_blocker(&self, cell: LogicalCell) -> bool {
        self.inner.releases_static_blocker(cell)
    }
    fn admits_door_entry(&self, requirement: crate::map::door::DoorEntryRequirement) -> bool {
        self.inner.admits_door_entry(requirement)
    }
    fn suppresses_native_teleport(&self, cell: LogicalCell) -> bool {
        self.inner.suppresses_native_teleport(cell)
    }
    fn admits_blocked_native_transition(&self, cell: LogicalCell) -> bool {
        self.inner.admits_blocked_native_transition(cell)
    }
    fn owns_native_transition(&self, cell: LogicalCell) -> bool {
        self.inner.owns_native_transition(cell)
    }
}
