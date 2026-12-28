//! Core part of `gameplay_transport::arena_match::portal_step`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

// Retry briefly while STEP owns the spell lane. If the gate is still busy,
// the next movement can retry from the portal's origin snapshot.
const PORTAL_GATE_RETRY_DELAY: Duration = Duration::from_millis(5);

const PORTAL_GATE_RETRIES: usize = 4;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn await_arena_portal_gate(&self) -> bool {
        for _ in 0..PORTAL_GATE_RETRIES {
            if self.states.arena_matches.command.try_lock().is_ok() {
                return true;
            }
            tokio::time::sleep(PORTAL_GATE_RETRY_DELAY).await;
        }
        self.states.arena_matches.command.try_lock().is_ok()
    }
}
