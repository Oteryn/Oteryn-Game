use super::*;
use oteryn_gameplay_world_change::counter::{CounterKind, Credit, feedback};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn announce_phase_credit(
        &self,
        credits: &[(CounterKind, Credit)],
        changed: bool,
    ) {
        for &(kind, credit) in credits {
            let Some((gate, text)) = feedback::speech(kind, credit, changed) else {
                continue;
            };
            let runtime = self.runtime.lock().await;
            if runtime.owner_fence().is_err() {
                return;
            }
            let Ok(players) = runtime.positioned_melee_census() else {
                return;
            };
            for (_, position, session) in players {
                let at = position.position();
                if let Some(session) = session
                    && gate.contains((at.x, at.y, at.floor))
                {
                    self.states.chat.push_system_feedback(session, text);
                }
            }
        }
    }
}
