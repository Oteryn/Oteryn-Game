//! The parts of a quest script that move players, change creatures or start without a player:
//! refusals with a landing, forms, steps and deaths of creatures, and scripts that repeat.
use super::scripts::{BossWaits, Guards, Turn, inside, place_of, shows};
use super::*;
use crate::foundation::MovementFacing;
use crate::map::facts::MonsterStep;
use crate::map::floor::prepare_quest_step_refusal;
use oteryn_gameplay_domain::domain::carrier_values::CarrierError;
use oteryn_gameplay_entities::OwnerDamageCommand;
use oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::quest_scripts::{
    self, Check, Condition, Direction, FormHealth, Script,
};
use oteryn_protocol_oteryn::world_object::UseIntent;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

const MAX_TRIGGERS: usize = 1_024;

/// A script that a creature started. It runs in the next owner cycle.
#[derive(Clone, Copy, Debug)]
pub(in crate::gameplay_transport) struct Trigger {
    script: &'static Script,
    turn: Turn,
}

fn on_map(at: MovementLocalPosition) -> Option<Position> {
    let at = native(at)?;
    Some(Position {
        x: at.x,
        y: at.y,
        floor: at.floor,
    })
}

/// A number for this event of this creature. The identity already names the run of the Channel.
fn creature_event(actor: ExactActorRef, kind: &[u8], number: u64) -> Option<CommandId> {
    let digest = Sha256::new()
        .chain_update(b"oteryn:quest-script-creature:v1")
        .chain_update(actor.placement_identity())
        .chain_update(kind)
        .chain_update(number.to_be_bytes())
        .finalize();
    let mut id = [0; 8];
    id.copy_from_slice(&digest[..8]);
    CommandId::new(u64::from_be_bytes(id).max(1)).ok()
}

fn wait_for_owner(states: &ChannelSpellStates, trigger: Trigger) {
    let Ok(mut waiting) = states.script_triggers.lock() else {
        return;
    };
    if waiting.len() >= MAX_TRIGGERS {
        super::super::operator_event("event=quest_script_refused reason=triggers_full");
        return;
    }
    waiting.push(trigger);
    states.owner_wake.notify_one();
}

pub(in crate::gameplay_transport) fn note_creature_step(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    step: MonsterStep,
) {
    if !quest_scripts::has_creature_triggers() {
        return;
    }
    let (Some(from), Some(at)) = (on_map(step.from), on_map(step.to)) else {
        return;
    };
    let scripts = quest_scripts::at_creature_step(at);
    if scripts.is_empty() {
        return;
    }
    let (Ok(creature), Ok(position)) = (
        runtime.current_live_creature_identity(step.actor),
        runtime.read_movement_actor_position(step.actor),
    ) else {
        return;
    };
    let Some(id) = creature_event(step.actor, b"step", position.revision()) else {
        return;
    };
    for (on, script) in scripts {
        if on.creatures.iter().any(|key| key.as_bytes() == creature) {
            let turn = Turn {
                actor: step.actor,
                session: None,
                id,
                at,
                from: Some(from),
            };
            wait_for_owner(states, Trigger { script, turn });
        }
    }
}

/// A familiar starts nothing.
pub(in crate::gameplay_transport) fn note_death(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    target: ExactActorRef,
) {
    if !quest_scripts::has_creature_triggers() {
        return;
    }
    let Ok(snapshot) = runtime.companion_snapshot_including_dead(target) else {
        return;
    };
    if snapshot.state.policy.is_familiar {
        return;
    }
    let scripts = quest_scripts::at_death(snapshot.state.policy.definition_key.as_str());
    let Some(at) = runtime
        .read_movement_actor_position(target)
        .ok()
        .and_then(|at| on_map(at.position()))
    else {
        return;
    };
    let Some(id) = creature_event(target, b"death", 0) else {
        return;
    };
    for (on, script) in scripts {
        if on.area.is_none_or(|area| area.contains(at)) {
            let turn = Turn {
                actor: target,
                session: None,
                id,
                at,
                from: None,
            };
            wait_for_owner(states, Trigger { script, turn });
        }
    }
}

/// One draw of this die in `1..=of`, fixed by the trigger: every band of it reads the same number.
pub(super) fn roll(runtime: &ChannelRuntimeV1, turn: &Turn, (die, of): (u8, u16)) -> Option<u16> {
    let mut digest = Sha256::new()
        .chain_update(b"oteryn:quest-script-roll:v1")
        .chain_update(turn.id.get().to_be_bytes())
        .chain_update(of.to_be_bytes())
        .chain_update([die]);
    match &turn.session {
        Some(session) => digest.update(session.as_bytes()),
        None => digest.update(turn.actor.placement_identity()),
    }
    let digest = digest.finalize();
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest[..16]);
    let value = deterministic_decision_u64(
        &GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest()),
        DecisionOccurrenceId::from_bytes(occurrence),
        "quest.script.roll",
        0,
    )
    .ok()?;
    u16::try_from(crate::spell::uniform_draw(value, 1, i64::from(of))).ok()
}

pub(super) fn facing(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> Option<Direction> {
    Some(match runtime.read_actor_position(actor).ok()?.facing()? {
        MovementFacing::North => Direction::North,
        MovementFacing::East => Direction::East,
        MovementFacing::South => Direction::South,
        MovementFacing::West => Direction::West,
    })
}

/// Only while the creature still stands where it started the script, and its old tile is free.
pub(super) fn send_back(runtime: &mut ChannelRuntimeV1, turn: &Turn, from: Position) -> bool {
    let to = local(from);
    if !runtime.contains_live_creature(turn.actor) || !runtime.native_summon_cell_free(to) {
        return false;
    }
    let mut movement = runtime.borrow_movement_position();
    let Ok(before) = movement.read(turn.actor) else {
        return false;
    };
    before.position() == local(turn.at)
        && movement
            .commit_creature_relocation(turn.actor, before, to)
            .is_ok()
}

/// The words of a refusal. A retry time that could not be read tells nothing false.
fn refusal_words(condition: &Condition, waits: &BossWaits) -> Option<String> {
    let message = condition.message.as_deref()?;
    let Check::BossReady { boss } = &condition.check else {
        return Some(message.to_owned());
    };
    let left = *waits.get(boss.as_str())?;
    Some(message.replace("{time}", &court_warlock::time_in_words(left)))
}

/// Lowers the life of a creature without a kill and without credit for anyone.
fn lower_health(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    health: i64,
    now_us: u64,
) -> Result<(), CarrierError> {
    let before = runtime.companion_snapshot(actor)?;
    let damage = before.health - health.max(1);
    if damage <= 0 {
        return Ok(());
    }
    let occurrence = format!(
        "quest-script-form:{}:{now_us}",
        actor.actor_local_generation()
    );
    let mut binding = occurrence.as_bytes().to_vec();
    binding.extend_from_slice(b"\0quest-script-form-v1");
    // A guard of the encounter would take a part of this away.
    let guard = runtime.encounter_damage_rule(actor);
    if guard.is_some() {
        runtime.set_encounter_damage_rule(actor, EncounterDamageRule::Reduction { percent: 0 })?;
    }
    let lowered = runtime
        .borrow_exact_actor_commit_at_us(now_us)
        .commit_raw_creature_damage_batch(
            &[actor],
            OwnerDamageCommand {
                target: before.state.policy.definition_key.as_bytes(),
                occurrence: occurrence.as_bytes(),
                binding: &binding,
                damage,
            },
            |_| Ok(()),
        );
    if let Some(guard) = guard {
        runtime.set_encounter_damage_rule(actor, guard)?;
    }
    lowered
}

/// The scripts of one carried-item row between their conditions and the commit. Dropping it
/// opens the locks that the trigger took.
pub(in crate::gameplay_transport) struct RewardScripts<'a> {
    registry: &'a std::sync::Mutex<super::scripts::Scripts>,
    /// Nothing when the row has no script.
    pending: Option<(String, Turn)>,
}

impl Drop for RewardScripts<'_> {
    fn drop(&mut self) {
        if let Some((callback, turn)) = self.pending.take()
            && let Ok(mut registry) = self.registry.lock()
        {
            registry.fail(&callback, &turn);
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Read before the Channel guards are taken, and only for a script that asks.
    pub(super) async fn boss_waits(&self, turn: &Turn, scripts: &[&'static Script]) -> BossWaits {
        let mut waits = BossWaits::new();
        let bosses: Vec<&'static str> = scripts
            .iter()
            .copied()
            .flat_map(|script: &'static Script| script.bosses())
            .collect();
        let (false, Some(session)) = (bosses.is_empty(), turn.session) else {
            return waits;
        };
        let Ok(Some(fence)) = self.current_quest_fence_durable(session).await else {
            return waits;
        };
        for boss in bosses {
            let left = self
                .root
                .read_boss_cooldown_left(self.character, self.holder, fence.item_fence(), boss)
                .await;
            if let Ok(Some(left)) = left {
                waits.insert(boss, left);
            }
        }
        waits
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
        if let (Some(text), Some(at)) = (&condition.say, place_of(runtime, turn.actor)) {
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
            self.move_player(
                (&mut *runtime, &mut *states),
                map,
                (turn.actor, session),
                to,
            );
        }
        if let (Some(effect), Some(at)) = (condition.effect, place_of(runtime, turn.actor)) {
            map.facts.emit_movement_effect(tile(at), effect);
        }
    }

    /// One player to a tile on any floor, also when somebody stands there. A player with a
    /// protection-zone lock does not enter a protection zone this way.
    pub(super) fn move_player(
        &self,
        (runtime, states): Guards<'_, '_>,
        map: &BundleMap,
        (actor, session): (ExactActorRef, GameSessionId),
        to: Position,
    ) -> bool {
        let Ok(before) = runtime.read_actor_position(actor) else {
            return false;
        };
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let blocked = super::super::pvp_live::pz_blocked(states, actor, session, self.owner_now());
        let Ok(proof) = prepare_quest_step_refusal(
            runtime,
            self.movement_cells(),
            actor,
            session,
            before,
            local(to),
            blocked,
            &closed,
        ) else {
            return false;
        };
        let Ok(after) = runtime.commit_source_step(proof) else {
            return false;
        };
        let now = self.owner_now().get();
        stage_quest_step_stairhop(runtime, states, actor, session, now);
        states.stage_special_movement_step(
            runtime,
            map,
            actor,
            session,
            now,
            Some(before.position()),
            after.position(),
            None,
        );
        states.stage_underwater_step(
            runtime,
            actor,
            session,
            now,
            underwater(map, before.position()),
            underwater(map, after.position()),
        );
        true
    }

    pub(super) fn change_creature(
        &self,
        runtime: &mut ChannelRuntimeV1,
        (actor, to): (ExactActorRef, &str),
        health: FormHealth,
        now_us: u64,
    ) -> Result<(), CarrierError> {
        self.active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or(CarrierError::PlanConflict)?
            .install_companion_policies(runtime)
            .map_err(|_| CarrierError::PlanConflict)?;
        let maximum = runtime.companion_policy(to)?.maximum_health;
        // The life falls first: the new form may hold less than the old one has.
        lower_health(runtime, actor, maximum, now_us)?;
        let snapshot = runtime.companion_snapshot(actor)?;
        let change = runtime.prepare_creature_profile_transformation(&snapshot, to)?;
        runtime.commit_creature_profile_transformation(change)?;
        match health {
            FormHealth::Keep => Ok(()),
            FormHealth::Full => runtime.restore_encounter_creature_health(actor),
        }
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
            let turn = Turn {
                actor,
                session: None,
                id,
                at,
                from: None,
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
        let at = {
            let runtime = self.runtime.lock().await;
            let target = intent.use_with.and_then(|wanted| {
                let entities = runtime.visible_entities();
                let target = entities.creatures.iter().find(|creature| {
                    creature.actor.placement_identity() == wanted.identity
                        && creature.generation == wanted.generation
                });
                target.map(|creature| creature.actor)
            });
            place_of(&runtime, target.unwrap_or(actor))?
        };
        let turn = Turn::of_player(actor, command, at);
        self.scripts_admit(callback, &turn)
            .await
            .then(|| RewardScripts {
                registry,
                pending: Some((callback.to_owned(), turn)),
            })
    }

    pub(in crate::gameplay_transport) async fn settle_reward_scripts(
        &self,
        mut scripts: RewardScripts<'_>,
        result: UseDisposition,
    ) {
        if let Some((callback, turn)) = scripts.pending.take() {
            self.settle_scripts(&callback, &turn, result).await;
        }
    }
}

#[cfg(test)]
#[path = "script_actors_tests.rs"]
mod tests;
