//! The World time and the boss fight that a USE row waits for.

use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::world_clock::{DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS, WorldClockSource, in_world_time};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::local;
use oteryn_gameplay_quests::quest::callback_gates;
use oteryn_gameplay_quests::quest::callback_gates::{FightPart, WorldTime};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};

pub fn on_time(time: WorldTime, utc_ms: Option<u64>) -> bool {
    utc_ms
        .and_then(|now| WorldClockSource::new(DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS).tibian_minute(now))
        .is_some_and(|minute| in_world_time(minute, time.from.into(), time.to.into()))
}

/// Whether a row with a tool takes the place of the bare desk.
pub fn replaces_bare_desk() -> bool {
    callback_gates::rows()
        .iter()
        .any(|gate| gate.fight == Some(FightPart::LibraryDesk))
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// The committed row moves the fight on. A fight that ended meanwhile stays as it is.
    pub async fn settle_gate(
        &self,
        callback: &Callback,
        (actor, session): (ExactActorRef, GameSessionId),
        at: Position,
    ) {
        if callback_gates::of(&callback.key).and_then(|gate| gate.fight)
            != Some(FightPart::LibraryDesk)
        {
            return;
        }
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        states
            .encounter_phases
            .unleash_library_desk(&runtime, actor, session, local(at));
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Asked before anything of the row is written. A refused player reads the message.
    pub async fn gate_admits(
        &self,
        callback: &Callback,
        (actor, session): (ExactActorRef, GameSessionId),
        at: Position,
    ) -> bool {
        let Some(gate) = callback_gates::of(&callback.key) else {
            return true;
        };
        #[cfg(any(test, feature = "test-support"))]
        let now = crate::gameplay_transport::quest_callbacks::threatened_dreams::LIGHT_TEST_TIME
            .try_with(|now| *now)
            .ok();
        #[cfg(not(any(test, feature = "test-support")))]
        let now = None;
        let now = now.or_else(|| self.host.world_clock_utc_ms());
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
}
