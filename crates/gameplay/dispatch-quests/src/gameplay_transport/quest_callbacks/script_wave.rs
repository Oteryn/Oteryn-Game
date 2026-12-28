//! The `wave` action of a quest script: a creature strikes the players before it, and a player
//! who holds the guard of the wave takes less.
use super::free_line;
use super::script_actors::facing;
use super::scripts::{creatures_inside, place_of, reached};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::{
    LockOwner, Turn,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::vitals::hurt;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, tile};
use oteryn_gameplay_quests::quest::quest_scripts::Wave;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// `place` is the number of the step and of the action, which fixes the draws.
    pub fn strike_before(
        &self,
        (runtime, states): (&ChannelRuntimeV1, &mut ChannelSpellStates),
        map: &BundleMap,
        (turn, place): (&Turn, (usize, usize)),
        wave: &Wave,
    ) {
        let now = self.owner_now().get();
        let kind = std::slice::from_ref(&wave.creature);
        for (creature, from, _) in creatures_inside(runtime, kind, &wave.area) {
            let Some(look) = facing(runtime, creature) else {
                continue;
            };
            let tiles: Vec<_> = wave
                .tiles(from, look)
                .filter(|to| free_line(map, local(from), tile(*to)))
                .collect();
            if let Some(effect) = wave.effect {
                for at in &tiles {
                    map.facts.emit_movement_effect(tile(*at), effect);
                }
            }
            let mut occurrence = turn.id.get().to_be_bytes().to_vec();
            occurrence.extend_from_slice(&place.0.to_be_bytes());
            occurrence.extend_from_slice(&place.1.to_be_bytes());
            occurrence.extend_from_slice(&creature.placement_identity());
            for player in reached(runtime, states, turn, Some(&wave.area)) {
                let Some(at) = place_of(runtime, player.0).filter(|at| tiles.contains(at)) else {
                    continue;
                };
                let guard = wave.guard.as_ref().filter(|guard| {
                    let key = (guard.lock.clone(), LockOwner::Player(player.1));
                    self.states
                        .quest_callbacks
                        .scripts
                        .lock()
                        .is_ok_and(|mut scripts| scripts.use_lock(&key, guard.uses, now))
                });
                let (harm, text) =
                    guard.map_or((&wave.harm, &wave.text), |guard| (&guard.harm, &guard.text));
                if !hurt(states, runtime, player, harm, &occurrence, now) {
                    continue;
                }
                if let Some(effect) = harm.effect {
                    map.facts.emit_movement_effect(tile(at), effect);
                }
                if let Some(text) = text {
                    self.states.chat.push_quest_feedback(player.1, text);
                }
            }
        }
    }
}
