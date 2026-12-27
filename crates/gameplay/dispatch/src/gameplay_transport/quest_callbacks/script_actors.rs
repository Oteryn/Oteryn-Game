//! The parts of a quest script that move players, change creatures or start without a player:
//! refusals with a landing, forms, steps and deaths of creatures, and scripts that repeat.
use super::scripts::{BossWaits, Guards, Turn, place_of};
use super::*;
use oteryn_gameplay_quests::quest::quest_scripts;
use oteryn_gameplay_quests::quest::quest_scripts::{Check, Condition, Script};
use oteryn_protocol_oteryn::world_object::UseIntent;

#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_actors::Trigger;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_actors::creature_event;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::turn_player;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::{RewardScripts, note_death};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::{chosen, roll};
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::{facing, move_creature};

/// The words of a refusal. A retry time that could not be read tells nothing false.
fn refusal_words(condition: &Condition, waits: &BossWaits) -> Option<String> {
    let message = condition.message.as_deref()?;
    let Check::BossReady { boss, .. } = &condition.check else {
        return Some(message.to_owned());
    };
    let left = *waits.get(boss.as_str())?;
    Some(message.replace("{time}", &court_warlock::time_in_words(left)))
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn boss_waits(&self, turn: &Turn, scripts: &[&'static Script]) -> BossWaits {
        self.quests().boss_waits(turn, scripts).await
    }

    /// Tells the player why, and takes the player to the landing of the refusal.
    pub(super) fn refuse(
        &self,
        (runtime, states): Guards<'_, '_>,
        map: &BundleMap,
        (turn, session): (&Turn, GameSessionId),
        condition: &Condition,
        waits: &BossWaits,
    ) {
        if let Some(words) = refusal_words(condition, waits) {
            self.states.chat.push_quest_feedback(session, &words);
        }
        if let Some(way) = condition.face {
            turn_player(runtime, turn.actor, way);
        }
        let above = condition.say_at.or_else(|| place_of(runtime, turn.actor));
        if let (Some(text), Some(at)) = (&condition.say, above) {
            map.facts
                .emit_movement_speech(crate::map::facts::MovementSpeech {
                    speaker: turn.actor,
                    position: tile(at),
                    talk_type: 36,
                    text: text.clone(),
                    captured_name: None,
                });
        }
        if let Some(to) = condition.to {
            let left = place_of(runtime, turn.actor);
            let moved = self.move_player(
                (&mut *runtime, &mut *states),
                map,
                (turn.actor, session),
                to,
            );
            if let (true, Some(effect), Some(left)) = (moved, condition.leave_effect, left) {
                map.facts.emit_movement_effect(tile(left), effect);
            }
        }
        if let (Some(effect), Some(at)) = (condition.effect, place_of(runtime, turn.actor)) {
            map.facts.emit_movement_effect(tile(at), effect);
        }
    }

    pub(super) fn move_player(
        &self,
        arg1: Guards<'_, '_>,
        map: &BundleMap,
        arg3: (ExactActorRef, GameSessionId),
        to: Position,
    ) -> bool {
        self.quests().move_player(arg1, map, arg3, to)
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
