//! Core part of `gameplay_transport::npc_command::jimmy`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;

#[cfg(any(test, feature = "test-support"))]
impl NpcConversations {
    pub fn jimmy_roster_for_fixture(&self) -> Result<Vec<ExactActorRef>, &'static str> {
        self.jimmy_assassins
            .lock()
            .map(|actors| actors.clone())
            .map_err(|_| "Jimmy roster")
    }
}
