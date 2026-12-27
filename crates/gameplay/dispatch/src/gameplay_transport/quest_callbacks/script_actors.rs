//! The parts of a quest script that move players, change creatures or start without a player:
//! refusals with a landing, forms, steps and deaths of creatures, and scripts that repeat.
use super::scripts::{BossWaits, Guards, Turn, place_of};
use super::*;
use oteryn_gameplay_quests::quest::quest_scripts;
use oteryn_gameplay_quests::quest::quest_scripts::Condition;
use oteryn_protocol_oteryn::world_object::UseIntent;

#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_actors::Trigger;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_actors::creature_event;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::{RewardScripts, note_death};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::{chosen, roll};
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::{facing, move_creature};
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::refusal_words;

impl ComposedFreshAdmission<'_, '_, '_> {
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

    /// Asks the scripts of a carried-item row. Nothing means that a condition refused the use.
    pub(in crate::gameplay_transport) async fn admit_reward_scripts(
        &self,
        callback: &str,
        actor: ExactActorRef,
        command: CommandRef,
        intent: &UseIntent,
    ) -> Option<RewardScripts<'_>> {
        let registry = &self.states.quest_callbacks.scripts;
        if quest_scripts::of_callback(callback).is_empty() {
            return Some(RewardScripts {
                registry,
                pending: None,
            });
        }
        // The tile of the creature that the item is used on, else the player's own.
        let (target, at) = {
            let runtime = self.runtime.lock().await;
            let target = intent.use_with.and_then(|wanted| {
                let entities = runtime.visible_entities();
                let target = entities.creatures.iter().find(|creature| {
                    creature.actor.placement_identity() == wanted.identity
                        && creature.generation == wanted.generation
                });
                target.map(|creature| creature.actor)
            });
            (target, place_of(&runtime, target.unwrap_or(actor))?)
        };
        let mut turn = Turn::of_player(actor, command, at);
        turn.target = target;
        self.scripts_admit(callback, &turn)
            .await
            .then(|| RewardScripts {
                registry,
                pending: Some((callback.to_owned(), turn)),
            })
    }

    pub(in crate::gameplay_transport) async fn settle_reward_scripts(
        &self,
        scripts: RewardScripts<'_>,
        result: UseDisposition,
    ) {
        self.quests().settle_reward_scripts(scripts, result).await;
    }
}

#[cfg(test)]
#[path = "script_actors_tests.rs"]
mod tests;
