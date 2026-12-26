//! Core part of `gameplay_transport::grizzly_kills::guardians`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::content::NativeEntryMovementCells;
use crate::gameplay_transport::encounter_phases::placement;
use oteryn_gameplay_encounters::bosses::phase_controller::ferumbras::FerumbrasEncounter;

#[derive(Debug)]
pub struct GuardianSlot {
    pub key: String,
    pub ordinal: u8,
    pub actor: Option<ExactActorRef>,
    pub phase: Option<LinkedGuardian>,
    pub retry_at: u64,
}

#[derive(Debug)]
pub struct LinkedGuardian {
    pub fight: FerumbrasEncounter,
    pub cells: NativeEntryMovementCells,
}

impl LinkedGuardian {
    pub fn advance(&mut self, runtime: &mut ChannelRuntimeV1) {
        // Failed placement is retried on the existing guardian refresh.
        let _ = self
            .fight
            .advance(runtime, |runtime, at| placement(&self.cells, runtime, at));
    }
}

impl GuardianSlot {
    pub fn terminal_credit(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Option<&str> {
        self.phase
            .as_ref()
            .filter(|phase| phase.fight.terminal() == Some(actor) && phase.fight.completed(runtime))
            .map(|_| self.key.as_str())
    }
}
