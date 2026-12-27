//! The World time and the boss fight that a USE row waits for.
use super::*;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::callback_gates;
use oteryn_gameplay_quests::quest::callback_gates::FightPart;
#[cfg(test)]
use oteryn_gameplay_quests::quest::callback_gates::WorldTime;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::callback_gates::{on_time};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::callback_gates::{replaces_bare_desk};

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Asked before anything of the row is written. A refused player reads the message.
    pub(super) async fn gate_admits(
        &self,
        callback: &Callback,
        (actor, session): (ExactActorRef, GameSessionId),
        at: Position,
    ) -> bool {
        let Some(gate) = callback_gates::of(&callback.key) else {
            return true;
        };
        #[cfg(test)]
        let now = super::threatened_dreams::LIGHT_TEST_TIME
            .try_with(|now| *now)
            .ok();
        #[cfg(not(test))]
        let now = None;
        let now = now.or_else(|| self.world_clock_utc_ms());
        let in_time = gate.world_time.is_none_or(|time| on_time(time, now));
        let admitted = in_time
            && match gate.fight {
                None => true,
                Some(FightPart::LibraryDesk) => {
                    let runtime = self.runtime.lock().await;
                    let states = self.states.spell_states.lock().await;
                    states
                        .encounter_phases
                        .library_desk_waits(&runtime, actor, session, local(at))
                }
            };
        if let Some(message) = gate.message.filter(|_| !admitted) {
            self.states.chat.push_quest_feedback(session, message);
        }
        admitted
    }

    pub(super) async fn settle_gate(
        &self,
        callback: &Callback,
        arg2: (ExactActorRef, GameSessionId),
        at: Position,
    ) {
        self.quests().settle_gate(callback, arg2, at).await;
    }
}

#[cfg(test)]
#[path = "callback_gates_tests.rs"]
mod tests;
