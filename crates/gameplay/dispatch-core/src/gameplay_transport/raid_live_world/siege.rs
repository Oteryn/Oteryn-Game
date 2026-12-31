//! A breached gate admits the native inbound teleport until the World resets.
//! The independent outbound teleport is always available.
use crate::content::LogicalCell;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, ScopeOwnershipGeneration};
use crate::map::door::DoorEntryRequirement;
use crate::map::floor::CellBlocker;

#[derive(serde::Deserialize)]
pub struct Gate {
    pub raid: String,
    pub breach: String,
    entry: [i32; 3],
    landing: [i32; 3],
}

pub fn gate() -> Option<&'static Gate> {
    static GATE: std::sync::OnceLock<Option<Gate>> = std::sync::OnceLock::new();
    GATE.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/encounters/raids/siege-gate.json"
        ))
        .ok()
    })
    .as_ref()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub generation: ScopeOwnershipGeneration,
    pub epoch: u64,
}

pub struct Barrier<'a> {
    pub inner: &'a dyn CellBlocker,
    pub open: bool,
}
impl CellBlocker for Barrier<'_> {
    fn ground_height(&self, position: crate::map::overlay::TilePos) -> usize {
        self.inner.ground_height(position)
    }
    fn permits_party_walkthrough(
        &self,
        runtime: &ChannelRuntimeV1,
        mover: (ExactActorRef, GameSessionId),
        occupant: (ExactActorRef, GameSessionId),
    ) -> bool {
        self.inner
            .permits_party_walkthrough(runtime, mover, occupant)
    }
    fn permits_house_door(&self, cell: LogicalCell) -> bool {
        self.inner.permits_house_door(cell)
    }
    fn releases_static_blocker(&self, cell: LogicalCell) -> bool {
        self.inner.releases_static_blocker(cell)
    }
    fn blocks(&self, cell: LogicalCell) -> bool {
        self.inner.blocks(cell)
            || (!self.open
                && gate().is_some_and(|g| [g.entry, g.landing].contains(&[cell.x, cell.y, cell.z])))
    }
    fn admits_door_entry(&self, r: DoorEntryRequirement) -> bool {
        self.inner.admits_door_entry(r)
    }
    fn admits_blocked_native_transition(&self, c: LogicalCell) -> bool {
        self.inner.admits_blocked_native_transition(c)
    }
    fn owns_native_transition(&self, c: LogicalCell) -> bool {
        self.inner.owns_native_transition(c)
    }
    fn suppresses_native_teleport(&self, c: LogicalCell) -> bool {
        self.inner.suppresses_native_teleport(c)
    }
}
