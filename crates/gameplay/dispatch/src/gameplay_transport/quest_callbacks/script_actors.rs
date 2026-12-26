//! The parts of a quest script that move players, change creatures or start without a player:
//! refusals with a landing, forms, steps and deaths of creatures, and scripts that repeat.
use super::scripts::{BossWaits, Guards, Scripts, Turn, creatures_inside, inside, place_of, shows};
use super::*;
use crate::foundation::MovementFacing;
use crate::gameplay_transport::owner_copy::OwnerCopies;
use crate::map::facts::MonsterStep;
use crate::map::floor::prepare_quest_step_refusal;
use oteryn_gameplay_domain::domain::carrier_values::CarrierError;
use oteryn_gameplay_entities::OwnerDamageCommand;
use oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::quest_scripts::{
    self, Area, Check, Condition, Direction, FormHealth, Script,
};
use oteryn_protocol_oteryn::world_object::UseIntent;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const MAX_TRIGGERS: usize = 1_024;
/// The hits on one creature that one owner cycle answers.
const MAX_HITS: usize = 16;
/// How often the scripts of worn items look.
const LOOK_US: u64 = 1_000_000;

/// A script that a creature started. It runs in the next owner cycle.
#[derive(Clone, Debug)]
pub(in crate::gameplay_transport) struct Trigger {
    script: &'static Script,
    turn: Turn,
}

/// A player who hurt the creature that died, or belongs to the party of the first of them.
#[derive(Clone, Debug)]
pub(super) struct Killer {
    pub(super) actor: ExactActorRef,
    pub(super) session: GameSessionId,
    pub(super) hurt: bool,
    pub(super) top: bool,
    pub(super) party: bool,
    /// What the player wore when the creature died, when it was known.
    pub(super) worn: Option<Arc<[String]>>,
}

/// The equipment copies of the Channel, for a death that the monster owner settles. Nothing
/// before the first owner cycle.
#[derive(Default)]
pub(in crate::gameplay_transport) struct WornCopies(Option<Arc<OwnerCopies>>);

impl std::fmt::Debug for WornCopies {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("WornCopies")
            .field(&self.0.is_some())
            .finish()
    }
}

/// The keys of what this player wears, from the memory of the Channel.
pub(super) fn worn_keys(copies: &OwnerCopies, session: GameSessionId) -> Option<Arc<[String]>> {
    let copy = copies.worn(session)?;
    let items = &copy.equipment().items;
    Some(
        items
            .iter()
            .map(|item| item.definition.production_key.clone())
            .collect(),
    )
}

/// The players of this death who are still in the Channel, frozen when the creature dies.
fn killers_of(
    runtime: &ChannelRuntimeV1,
    target: ExactActorRef,
    copies: &WornCopies,
) -> Arc<[Killer]> {
    let hurt: BTreeSet<_> = runtime
        .all_source_player_damage_shares(target)
        .unwrap_or_default()
        .into_iter()
        .filter(|share| share.total != 0)
        .map(|share| *share.character.as_bytes())
        .collect();
    let top = runtime
        .top_damage_contributor(target)
        .ok()
        .and_then(|principal| principal.present());
    let party = top.as_ref().and_then(|top| {
        runtime
            .cached_world_party(top.actor, top.session)
            .ok()
            .flatten()
    });
    runtime
        .positioned_player_census()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(actor, _, session)| {
            // Also a player whose own write is under way.
            let (_, lease) = runtime.present_player_lease(actor).ok()?;
            let character = *lease.character_id().as_bytes();
            let mut killer = Killer {
                actor,
                session,
                hurt: hurt.contains(&character),
                top: top
                    .as_ref()
                    .is_some_and(|top| *top.character.as_bytes() == character),
                party: party.is_some_and(|party| {
                    party
                        .members
                        .iter()
                        .any(|member| member.character == character)
                }),
                worn: None,
            };
            if !(killer.hurt || killer.top || killer.party) {
                return None;
            }
            let copies = copies.0.as_deref();
            killer.worn = copies.and_then(|copies| worn_keys(copies, session));
            Some(killer)
        })
        .collect()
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
pub(super) fn creature_event(actor: ExactActorRef, kind: &[u8], number: u64) -> Option<CommandId> {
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
        if on.creatures.is_empty() || on.creatures.iter().any(|key| key.as_bytes() == creature) {
            let turn = Turn {
                from: Some(from),
                ..Turn::of_creature(step.actor, id, at)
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
    let asked = scripts.iter().any(|(_, script)| script.asks_killers());
    let killers = if asked {
        killers_of(runtime, target, &states.worn_copies)
    } else {
        Arc::default()
    };
    for (on, script) in scripts {
        if on.area.is_none_or(|area| area.contains(at)) {
            let turn = Turn {
                killers: Arc::clone(&killers),
                ..Turn::of_creature(target, id, at)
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

/// The roll of one creature among those that an action takes.
pub(super) fn chosen(
    runtime: &ChannelRuntimeV1,
    turn: &Turn,
    creature: ExactActorRef,
    percent: u8,
) -> bool {
    let Some(id) = creature_event(creature, b"choice", turn.id.get()) else {
        return false;
    };
    let own = Turn {
        actor: creature,
        session: None,
        id,
        ..turn.clone()
    };
    roll(runtime, &own, (0, 100)).is_some_and(|drawn| drawn <= u16::from(percent))
}

/// Puts a living creature on this tile, or on the first free one around it. Answers where.
pub(super) fn move_creature(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    to: Position,
    health: Option<u64>,
    now_us: u64,
) -> Result<Position, CarrierError> {
    let centre = local(to);
    let around = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)));
    let free = std::iter::once((0, 0))
        .chain(around)
        .map(|(dx, dy)| MovementLocalPosition {
            x: centre.x + dx,
            y: centre.y + dy,
            ..centre
        })
        .find(|cell| runtime.native_summon_cell_free(*cell))
        .ok_or(CarrierError::PlanConflict)?;
    let arrival = on_map(free).ok_or(CarrierError::PlanConflict)?;
    if let Some(health) = health.and_then(|health| i64::try_from(health).ok()) {
        if runtime.companion_snapshot(actor)?.health < health {
            runtime.restore_encounter_creature_health(actor)?;
        }
        lower_health(runtime, actor, health, now_us)?;
    }
    let mut movement = runtime.borrow_movement_position();
    let before = movement.read(actor)?;
    movement.commit_creature_relocation(actor, before, free)?;
    Ok(arrival)
}

/// The life of the first of these creatures.
pub(super) fn first_health(
    runtime: &ChannelRuntimeV1,
    kinds: &[String],
    area: &Area,
) -> Option<u64> {
    let (actor, _, _) = creatures_inside(runtime, kinds, area).into_iter().next()?;
    runtime.live_creature_health(actor)
}

/// Gives a living creature so much life back, at most its maximum.
pub(super) fn heal_creature(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    amount: u32,
    now_us: u64,
) -> Result<(), CarrierError> {
    let wanted = runtime
        .companion_snapshot(actor)?
        .health
        .saturating_add(i64::from(amount));
    runtime.restore_encounter_creature_health(actor)?;
    // Falls back to the wanted life; a creature that is full before stays full.
    lower_health(runtime, actor, wanted, now_us)
}

pub(super) fn facing(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> Option<Direction> {
    Some(match runtime.read_actor_position(actor).ok()?.facing()? {
        MovementFacing::North => Direction::North,
        MovementFacing::East => Direction::East,
        MovementFacing::South => Direction::South,
        MovementFacing::West => Direction::West,
    })
}

/// Turns the player in place. A player who already looks that way stays.
fn turn_player(runtime: &mut ChannelRuntimeV1, actor: ExactActorRef, way: Direction) {
    let way = match way {
        Direction::North => MovementFacing::North,
        Direction::East => MovementFacing::East,
        Direction::South => MovementFacing::South,
        Direction::West => MovementFacing::West,
    };
    let Ok(before) = runtime.read_actor_position(actor) else {
        return;
    };
    if before.facing() != Some(way) {
        // A turn that another writer beat is only a look.
        let _ = runtime.borrow_movement_position().commit_turn(before, way);
    }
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
    let Check::BossReady { boss, .. } = &condition.check else {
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

fn known_of(
    scripts: &Scripts,
    session: GameSessionId,
) -> impl Iterator<Item = (GameSessionId, [u8; 16])> + '_ {
    scripts
        .worn
        .iter()
        .filter(move |(known, _)| *known == session)
        .copied()
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Read before the Channel guards are taken, and only for a script that asks.
    pub(super) async fn boss_waits(&self, turn: &Turn, scripts: &[&'static Script]) -> BossWaits {
        let mut waits = BossWaits::new();
        let bosses: Vec<(&'static str, &'static [u8])> = scripts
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
        for (boss, days) in bosses {
            if !days.is_empty() {
                // Without a clock the boss stays unread, and its condition fails.
                let Some(now) = self.states.npc_conversations.schedule_now() else {
                    continue;
                };
                let today =
                    oteryn_gameplay_entities::rashid_schedule::server_save_weekday_index(now);
                if !days.iter().any(|day| usize::from(*day) == today) {
                    waits.entry(boss).or_insert(0);
                    continue;
                }
            }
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
