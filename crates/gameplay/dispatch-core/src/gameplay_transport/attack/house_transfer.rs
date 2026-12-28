//! Core part of `gameplay_transport::attack::house_transfer`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

impl ChannelAttackStates {
    pub fn house_transfer_ready(&self, destination: GameSessionId) -> bool {
        !self.entries.holds_session(destination)
    }

    /// Called inside the shared spell/attack publication after its native
    /// successor proof. Preserve modes, defence budgets and owner deadlines.
    pub fn move_house(
        &mut self,
        actor: ExactActorRef,
        source: GameSessionId,
        destination: GameSessionId,
    ) {
        if let Some(index) = self.index(actor, source) {
            self.entries.move_session(index, destination);
            let entry = &mut self.entries[index];
            // A held target names the previous scope. The native clear
            // operation preserves its in-fight deadline and stops chase.
            entry.clear_target();
            entry.forget_weapon();
        }
        // step_clocks are already keyed by the same exact actor, not session.
        // Pending kill settlements retain every original CommandRef/principal.
    }
}
