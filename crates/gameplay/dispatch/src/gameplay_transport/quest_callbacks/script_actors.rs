//! The parts of a quest script that move players, change creatures or start without a player:
//! refusals with a landing, forms, steps and deaths of creatures, and scripts that repeat.
use super::scripts::{BossWaits, Guards, Turn};
use super::*;
use oteryn_gameplay_quests::quest::quest_scripts::Condition;

#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_actors::Trigger;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_actors::creature_event;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::note_death;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::{chosen, roll};
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::{facing, move_creature};
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::refusal_words;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) fn refuse(
        &self,
        arg1: Guards<'_, '_>,
        map: &BundleMap,
        arg3: (&Turn, GameSessionId),
        condition: &Condition,
        waits: &BossWaits,
    ) {
        self.quests().refuse(arg1, map, arg3, condition, waits);
    }
}

#[cfg(test)]
#[path = "script_actors_tests.rs"]
mod tests;
