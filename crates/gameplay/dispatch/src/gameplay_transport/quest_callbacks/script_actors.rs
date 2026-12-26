//! The parts of a quest script that move players, change creatures or start without a player:
//! refusals with a landing, forms, steps and deaths of creatures, and scripts that repeat.
use super::scripts::{BossWaits, Guards, Turn, inside, place_of, shows};
use super::*;
use oteryn_gameplay_quests::quest::quest_scripts;
use oteryn_gameplay_quests::quest::quest_scripts::{Check, Condition, Script};
use oteryn_protocol_oteryn::world_object::UseIntent;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_actors::Trigger;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_actors::creature_event;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::{
    LOOK_US, MAX_HITS, known_of, turn_player,
};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::{RewardScripts, note_death};
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_actors::{chosen, facing, first_health, heal_creature, move_creature, roll, send_back, worn_keys};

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

    /// The steps and deaths of creatures since the last owner cycle.
    pub(super) async fn run_creature_scripts(&self) {
        if !quest_scripts::has_creature_triggers() {
            return;
        }
        let Some(map) = self.bundle_map() else {
            return;
        };
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        if states.worn_copies.0.is_none() {
            states.worn_copies.0 = Some(Arc::clone(&self.states.owner_copies));
        }
        let waiting = states
            .script_triggers
            .lock()
            .map(|mut waiting| std::mem::take(&mut *waiting))
            .unwrap_or_default();
        for Trigger { script, turn } in waiting {
            // A creature that another script of this tile took away steps on nothing.
            let gone = turn.from.is_some() && !runtime.contains_live_creature(turn.actor);
            let shown = match &script.on {
                quest_scripts::On::CreatureStep(on) => {
                    on.appearance.is_none_or(|shown| shows(map, turn.at, shown))
                }
                _ => true,
            };
            if !gone
                && shown
                && self.admits(
                    map,
                    (&mut runtime, &mut states),
                    &turn,
                    script,
                    &BossWaits::new(),
                )
            {
                self.start_script((&mut runtime, &mut states), map, script, turn);
            }
        }
    }

    /// The hits on creatures since the last owner cycle, while a player is near.
    pub(super) async fn run_hurt_scripts(&self) {
        let rows = quest_scripts::of_hurts();
        let Some(map) = self.bundle_map().filter(|_| !rows.is_empty()) else {
            return;
        };
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        let Ok(known) = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .map(|mut scripts| std::mem::take(&mut scripts.hits))
        else {
            return;
        };
        let mut seen = Vec::new();
        let mut started = Vec::new();
        for (number, (on, script)) in rows.iter().enumerate() {
            let near = inside(&runtime, &on.area);
            if !near.iter().any(|(_, _, session)| session.is_some()) {
                continue;
            }
            let half = (on.area.to.x - on.area.from.x).max(on.area.to.y - on.area.from.y) / 2 + 1;
            for (actor, at, _) in near.into_iter().filter(|(_, _, session)| session.is_none()) {
                let wanted = runtime
                    .current_live_creature_identity(actor)
                    .is_ok_and(|key| on.creatures.iter().any(|kind| kind.as_bytes() == key));
                let Ok((health, _, hits)) = runtime.encounter_health_and_hits(actor) else {
                    continue;
                };
                if !wanted {
                    continue;
                }
                let before = known
                    .iter()
                    .find(|(row, creature, _)| (*row, *creature) == (number, actor))
                    .map(|(_, _, hits)| *hits);
                let Some(before) = before else {
                    // The creature counts its hits from now on, in the whole area.
                    let centre = local(Position {
                        x: on.area.from.x + (on.area.to.x - on.area.from.x) / 2,
                        y: on.area.from.y + (on.area.to.y - on.area.from.y) / 2,
                        floor: at.floor,
                    });
                    let radius = u8::try_from(half).unwrap_or(u8::MAX);
                    if runtime
                        .track_encounter_hits_near(actor, centre, radius)
                        .is_ok()
                    {
                        seen.push((number, actor, hits));
                    }
                    continue;
                };
                seen.push((number, actor, hits));
                if on
                    .at_most_health
                    .is_some_and(|most| health > i64::from(most))
                {
                    continue;
                }
                for hit in (before..hits).take(MAX_HITS) {
                    if let Some(id) = creature_event(actor, b"hit", hit) {
                        let turn = Turn::of_creature(actor, id, at);
                        started.push(Trigger { script, turn });
                    }
                }
            }
        }
        if let Ok(mut scripts) = self.states.quest_callbacks.scripts.lock() {
            scripts.hits = seen;
        }
        for Trigger { script, turn } in started {
            if self.admits(
                map,
                (&mut runtime, &mut states),
                &turn,
                script,
                &BossWaits::new(),
            ) {
                self.start_script((&mut runtime, &mut states), map, script, turn);
            }
        }
    }

    /// The players who put on an item with a script since the last look, and those who wear one
    /// long enough for a script that repeats. A player who comes in with the item on counts.
    pub(super) async fn run_worn_scripts(&self) {
        let rows = quest_scripts::of_worn();
        let Some(map) = self.bundle_map().filter(|_| !rows.is_empty()) else {
            return;
        };
        let now = self.owner_now().get();
        let due = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .is_ok_and(|mut scripts| {
                let due = scripts.look_due_us <= now;
                if due {
                    scripts.look_due_us = now.saturating_add(LOOK_US);
                }
                due
            });
        if !due {
            return;
        }
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        let mut worn = BTreeSet::new();
        let mut worn_due = BTreeMap::new();
        let mut started = Vec::new();
        for (actor, _, session) in runtime.positioned_player_census().unwrap_or_default() {
            if states.is_dead(actor) {
                continue;
            }
            let Ok(scripts) = self.states.quest_callbacks.scripts.lock() else {
                return;
            };
            let Some(copy) = self.states.owner_copies.worn(session) else {
                // Not known now: what was worn stays known.
                worn.extend(known_of(&scripts, session));
                let due = scripts.worn_due.iter();
                worn_due.extend(
                    due.filter(|((known, ..), _)| *known == session)
                        .map(|(key, at)| (*key, *at)),
                );
                continue;
            };
            for item in &copy.equipment().items {
                let key = &item.definition.production_key;
                let one = (session, item.item_instance_id);
                let rows = rows.iter().enumerate();
                for (number, (on, script)) in rows.filter(|(_, (on, _))| on.items.contains(key)) {
                    worn.insert(one);
                    let (kind, event) = if let Some(ms) = on.every_ms {
                        let one = (session, item.item_instance_id, number);
                        let next = now.saturating_add(u64::from(ms) * 1_000);
                        let at = scripts.worn_due.get(&one).copied().unwrap_or(next);
                        worn_due.insert(one, if at <= now { next } else { at });
                        if at > now {
                            continue;
                        }
                        (b"wearing".as_slice(), now)
                    } else if scripts.worn.contains(&one) {
                        continue;
                    } else {
                        (b"worn".as_slice(), copy.equipment().revision)
                    };
                    let kind = [kind, item.item_instance_id.as_slice()].concat();
                    let id = creature_event(actor, &kind, event);
                    started.push((actor, session, id, *script));
                }
            }
        }
        if let Ok(mut scripts) = self.states.quest_callbacks.scripts.lock() {
            scripts.worn = worn;
            scripts.worn_due = worn_due;
        }
        for (actor, session, id, script) in started {
            let (Some(id), Some(at)) = (id, place_of(&runtime, actor)) else {
                continue;
            };
            let turn = Turn::of_player(actor, CommandRef::new(session, id), at);
            if self.admits(
                map,
                (&mut runtime, &mut states),
                &turn,
                script,
                &BossWaits::new(),
            ) {
                self.start_script((&mut runtime, &mut states), map, script, turn);
            }
        }
    }

    /// The scripts that repeat while a player is near.
    pub(super) async fn run_repeated_scripts(&self) {
        let rows = quest_scripts::repeated();
        let Some(map) = self.bundle_map().filter(|_| !rows.is_empty()) else {
            return;
        };
        let now = self.owner_now().get();
        let intervals: Vec<u32> = rows.iter().map(|(on, _)| on.every_ms).collect();
        let due = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .map(|mut scripts| scripts.take_repeats(&intervals, now))
            .unwrap_or_default();
        if due.is_empty() {
            return;
        }
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        for (on, script) in due.into_iter().filter_map(|number| rows.get(number)) {
            let Some((actor, at)) = inside(&runtime, &on.near)
                .into_iter()
                .find_map(|(actor, at, session)| session.map(|_| (actor, at)))
            else {
                continue;
            };
            let Some(id) = creature_event(actor, b"repeat", now) else {
                continue;
            };
            // The actor is only the nearest player, not a creature that the script knows.
            let turn = Turn {
                target: None,
                ..Turn::of_creature(actor, id, at)
            };
            if self.admits(
                map,
                (&mut runtime, &mut states),
                &turn,
                script,
                &BossWaits::new(),
            ) {
                self.start_script((&mut runtime, &mut states), map, script, turn);
            }
        }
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
