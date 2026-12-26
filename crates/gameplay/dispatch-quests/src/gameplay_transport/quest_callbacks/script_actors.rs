//! The parts of a quest script that move players, change creatures or start without a player:
//! refusals with a landing, forms, steps and deaths of creatures, and scripts that repeat.

use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementFacing, MovementLocalPosition,
};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::scripts::{BossWaits, Guards, creatures_inside};
use crate::gameplay_transport::quest_callbacks::stage_quest_step_stairhop;
use crate::map::boot::BundleMap;
use crate::map::floor::prepare_quest_step_refusal;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::OwnerCopies;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::local;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_actors::{
    Killer, Trigger, WornCopies, creature_event, on_map, wait_for_owner,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::{Scripts, Turn};
use oteryn_gameplay_domain::domain::carrier_values::CarrierError;
use oteryn_gameplay_entities::OwnerDamageCommand;
use oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::quest_scripts;
use oteryn_gameplay_quests::quest::quest_scripts::{Area, Direction, FormHealth, Script};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The hits on one creature that one owner cycle answers.
pub const MAX_HITS: usize = 16;

/// How often the scripts of worn items look.
pub const LOOK_US: u64 = 1_000_000;

/// The keys of what this player wears, from the memory of the Channel.
pub fn worn_keys(copies: &OwnerCopies, session: GameSessionId) -> Option<Arc<[String]>> {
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
pub fn killers_of(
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

/// A familiar starts nothing.
pub fn note_death(states: &ChannelSpellStates, runtime: &ChannelRuntimeV1, target: ExactActorRef) {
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
pub fn roll(runtime: &ChannelRuntimeV1, turn: &Turn, (die, of): (u8, u16)) -> Option<u16> {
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
pub fn chosen(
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
pub fn move_creature(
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
pub fn first_health(runtime: &ChannelRuntimeV1, kinds: &[String], area: &Area) -> Option<u64> {
    let (actor, _, _) = creatures_inside(runtime, kinds, area).into_iter().next()?;
    runtime.live_creature_health(actor)
}

/// Gives a living creature so much life back, at most its maximum.
pub fn heal_creature(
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

pub fn facing(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> Option<Direction> {
    Some(match runtime.read_actor_position(actor).ok()?.facing()? {
        MovementFacing::North => Direction::North,
        MovementFacing::East => Direction::East,
        MovementFacing::South => Direction::South,
        MovementFacing::West => Direction::West,
    })
}

/// Turns the player in place. A player who already looks that way stays.
pub fn turn_player(runtime: &mut ChannelRuntimeV1, actor: ExactActorRef, way: Direction) {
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
pub fn send_back(runtime: &mut ChannelRuntimeV1, turn: &Turn, from: Position) -> bool {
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

/// Lowers the life of a creature without a kill and without credit for anyone.
pub fn lower_health(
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
pub struct RewardScripts<'a> {
    pub registry: &'a std::sync::Mutex<
        oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::Scripts,
    >,
    /// Nothing when the row has no script.
    pub pending: Option<(String, Turn)>,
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

pub fn known_of(
    scripts: &Scripts,
    session: GameSessionId,
) -> impl Iterator<Item = (GameSessionId, [u8; 16])> + '_ {
    scripts
        .worn
        .iter()
        .filter(move |(known, _)| *known == session)
        .copied()
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Read before the Channel guards are taken, and only for a script that asks.
    pub async fn boss_waits(&self, turn: &Turn, scripts: &[&'static Script]) -> BossWaits {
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

    /// One player to a tile on any floor, also when somebody stands there. A player with a
    /// protection-zone lock does not enter a protection zone this way.
    pub fn move_player(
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
        let blocked =
            oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                states,
                actor,
                session,
                self.owner_now(),
            );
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

    pub fn change_creature(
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

    pub async fn settle_reward_scripts(
        &self,
        mut scripts: RewardScripts<'_>,
        result: UseDisposition,
    ) {
        if let Some((callback, turn)) = scripts.pending.take() {
            self.host.settle_scripts(&callback, &turn, result).await;
        }
    }
}
