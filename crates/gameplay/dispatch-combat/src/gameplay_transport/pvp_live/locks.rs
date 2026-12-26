//! Live combat locks and their fenced readmission refresh.

use crate::foundation::ExactActorRef;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;

/// Whether this session already carries a cached lock entry (from a PvP hit or a durable refresh).
pub fn tracked(
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> bool {
    states
        .pvp_locks
        .iter()
        .any(|(a, s, _)| *a == actor && *s == session)
}

/// Names the check that refused a combat-lock refresh; every caller sees one shared refusal.
pub fn refresh_refused(stage: &'static str) -> crate::durability::DurabilityError {
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=pvp_refresh_refused stage={stage}"
    ));
    crate::durability::DurabilityError::CommitRejected
}

pub struct PvpBlocker<'a> {
    pub inner: &'a dyn crate::map::floor::CellBlocker,
    pub cells: &'a crate::content::NativeEntryMovementCells,
    pub blocked: bool,
}

impl crate::map::floor::CellBlocker for PvpBlocker<'_> {
    fn permits_house_door(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.permits_house_door(cell)
    }

    fn releases_static_blocker(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.releases_static_blocker(cell)
    }

    fn admits_door_entry(&self, requirement: crate::map::door::DoorEntryRequirement) -> bool {
        self.inner.admits_door_entry(requirement)
    }

    fn blocks(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.blocks(cell)
            || (self.blocked
                && self
                    .cells
                    .spell_tiles()
                    .lookup(self.cells.scope(), cell)
                    .map_or(true, |t| t.flags().protection_zone))
    }
}
