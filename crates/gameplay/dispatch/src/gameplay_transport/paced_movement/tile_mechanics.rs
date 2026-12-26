//! Objects that react to a named creature on them, and objects that toggle by themselves: the
//! `creature_step` and `timed_toggle` rows of the quest mechanic tables.
use super::special_movement::{TileEntries, tile_entries, tile_position, transform};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::quest_callbacks::vitals::take_life;
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::EntryFacts;
use oteryn_gameplay_entities::OwnerDamageCommand;
use oteryn_gameplay_quests::quest::creature_steps::{CreatureStep, StepOutcome, TimedToggle};
use oteryn_gameplay_quests::quest::world_callbacks::{Harm, Position};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// Draws of one step; the same step of the same creature always draws the same values.
struct Draws {
    root: GameplayDecisionRoot,
    occurrence: [u8; 32],
}

impl Draws {
    fn new(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        row: &CreatureStep,
        (key, now): (u64, u64),
    ) -> Self {
        Self {
            root: GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest()),
            occurrence: Sha256::new()
                .chain_update(b"oteryn:creature-step:v1")
                .chain_update(row.key.as_bytes())
                .chain_update(actor.placement_identity())
                .chain_update(key.to_be_bytes())
                .chain_update(now.to_be_bytes())
                .finalize()
                .into(),
        }
    }

    fn draw(&self, index: u64, (minimum, maximum): (u32, u32)) -> Option<u32> {
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&self.occurrence[..16]);
        let value = deterministic_decision_u64(
            &self.root,
            DecisionOccurrenceId::from_bytes(bytes),
            "quest.creature_step",
            index,
        )
        .ok()?;
        u32::try_from(crate::spell::uniform_draw(
            value,
            i64::from(minimum),
            i64::from(maximum),
        ))
        .ok()
    }
}

/// The objects of the entered tile that react to this creature.
fn reacting<'a>(
    runtime: &ChannelRuntimeV1,
    map: &BundleMap,
    rows: &'a [CreatureStep],
    (actor, at): (ExactActorRef, TilePos),
    entries: &[(u64, EntryFacts)],
) -> Vec<(&'a CreatureStep, u64, EntryFacts)> {
    let position = Position {
        x: at.x,
        y: at.y,
        floor: at.floor,
    };
    let carries = |key, action| {
        map.facts
            .quest_callback_matches(key, None, Some(action), None)
    };
    let mut found = Vec::new();
    for row in rows {
        // One reaction for each row and step, as the donor's event runs once for its item id.
        if let Some((key, entry)) = entries.iter().find(|(key, entry)| {
            row.reacts(position, entry.appearance_id)
                && row.action.is_none_or(|action| carries(*key, action))
                && row
                    .except_action
                    .is_none_or(|action| !carries(*key, action))
        }) && runtime.matches_live_creature_identity(actor, row.creature.as_bytes())
        {
            found.push((row, *key, *entry));
        }
    }
    found
}

/// Runs the rows for one committed step of a creature.
pub(super) fn creature_entered(
    states: &mut ChannelSpellStates,
    runtime: &mut ChannelRuntimeV1,
    map: &BundleMap,
    rows: &[CreatureStep],
    (actor, to): (ExactActorRef, MovementLocalPosition),
    entries: &[(u64, EntryFacts)],
    now: u64,
) {
    if rows.is_empty() || map.overlay.runtime_scope() != runtime.binding().runtime_scope() {
        return;
    }
    let Some(at) = tile_position(to) else {
        return;
    };
    for (row, key, entry) in reacting(runtime, map, rows, (actor, at), entries) {
        let draws = Draws::new(runtime, actor, row, (key, now));
        let Some(outcome) = draws
            .draw(0, (1, u32::from(row.total_weight())))
            .and_then(|draw| u16::try_from(draw).ok())
            .and_then(|draw| row.outcome(draw))
        else {
            continue;
        };
        if !changes(states, map, outcome, &draws, (key, entry), now) {
            continue;
        }
        if let Some(effect) = outcome.effect {
            map.facts.emit_movement_effect(at, effect);
        }
        if let Some(harm) = &outcome.harm {
            for (index, victim) in (2..).zip(reached(runtime, map, (actor, to), outcome, harm)) {
                let Some(damage) = draws.draw(index, (harm.minimum, harm.maximum)) else {
                    continue;
                };
                match victim {
                    (player, Some(session)) => {
                        let _ = take_life(
                            states,
                            runtime,
                            (player, session),
                            harm.element,
                            damage,
                            now,
                        );
                    }
                    (creature, None) => hurt_creature(runtime, creature, &draws, damage, now),
                }
            }
        }
    }
}

/// Turns the object into the drawn one. A reaction whose object cannot turn does not happen.
fn changes(
    states: &ChannelSpellStates,
    map: &BundleMap,
    outcome: &StepOutcome,
    draws: &Draws,
    (key, entry): (u64, EntryFacts),
    now: u64,
) -> bool {
    let Some(becomes) = outcome.becomes else {
        return true;
    };
    // An object that a callback added has no facts of its own to come back to.
    let changed = key >> 62 != 2
        && draws
            .draw(1, (becomes.minimum_ms, becomes.maximum_ms))
            .is_some_and(|back| {
                map.facts.start_movement_decay(
                    key,
                    entry,
                    becomes.appearance,
                    now,
                    u64::from(back) * 1_000,
                )
            });
    if changed {
        states.owner_wake.notify_one();
    }
    changed
}

/// The victims of one hit, at most one for each tile, after its effect showed.
fn reached(
    runtime: &ChannelRuntimeV1,
    map: &BundleMap,
    (actor, to): (ExactActorRef, MovementLocalPosition),
    outcome: &StepOutcome,
    harm: &Harm,
) -> Vec<(ExactActorRef, Option<crate::foundation::GameSessionId>)> {
    let radius = i32::from(outcome.radius);
    if let Some(effect) = harm.effect {
        for y in -radius..=radius {
            let width = radius - y.abs();
            for x in -width..=width {
                if let Some(at) = tile_position(MovementLocalPosition {
                    x: to.x + x,
                    y: to.y + y,
                    ..to
                }) && map.overlay.base().tile(at.x, at.y, at.floor).is_some()
                {
                    map.facts.emit_movement_effect(at, effect);
                }
            }
        }
    }
    if radius == 0 {
        return vec![(actor, None)];
    }
    let Ok(near) = runtime.positioned_actors_near(to, u16::from(outcome.radius)) else {
        return Vec::new();
    };
    let mut tiles = BTreeSet::new();
    near.iter()
        .filter(|(_, position, _)| {
            let at = position.position();
            at.floor == to.floor
                && at.x.abs_diff(to.x) + at.y.abs_diff(to.y) <= u32::from(outcome.radius)
                && tiles.insert((at.x, at.y))
        })
        .map(|(actor, _, session)| (*actor, *session))
        .collect()
}

fn hurt_creature(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    draws: &Draws,
    damage: u32,
    now: u64,
) {
    let Ok(body) = runtime.companion_snapshot(actor) else {
        return;
    };
    let occurrence: String = draws
        .occurrence
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let damage = i64::from(damage);
    let mut binding = occurrence.as_bytes().to_vec();
    binding.push(0);
    binding.extend_from_slice(&damage.to_be_bytes());
    // A refused hit leaves the creature unhurt, as for every other trap.
    let _ = runtime
        .borrow_exact_actor_commit_at_us(now)
        .commit_raw_creature_damage_batch(
            &[actor],
            OwnerDamageCommand {
                target: body.state.policy.definition_key.as_bytes(),
                occurrence: occurrence.as_bytes(),
                binding: &binding,
                damage,
            },
            |_| Ok(()),
        );
}

/// The next change of every toggling row of this Channel.
pub(in crate::gameplay_transport) struct Toggles<'a>(Vec<(&'a TimedToggle, u64)>);

impl<'a> Toggles<'a> {
    pub(in crate::gameplay_transport) fn new(rows: &'a [TimedToggle], now: u64) -> Self {
        Self(rows.iter().map(|row| (row, now)).collect())
    }

    pub(in crate::gameplay_transport) fn next_due(&self) -> Option<u64> {
        self.0.iter().map(|(_, due)| *due).min()
    }

    pub(in crate::gameplay_transport) fn tick(&mut self, map: &BundleMap, now: u64) {
        for (row, due) in &mut self.0 {
            if *due > now {
                continue;
            }
            *due = now.saturating_add(u64::from(row.interval_ms) * 1_000);
            for position in &row.positions {
                toggle(map, row, *position);
            }
        }
    }
}

fn toggle(map: &BundleMap, row: &TimedToggle, position: Position) {
    let at = TilePos {
        x: position.x,
        y: position.y,
        floor: position.floor,
    };
    let Some(TileEntries { entries, .. }) = tile_entries(
        map,
        MovementLocalPosition {
            x: i32::from(at.x),
            y: i32::from(at.y),
            floor: -i16::from(at.floor),
        },
    ) else {
        return;
    };
    let shown = entries
        .iter()
        .find_map(|(key, entry)| row.next(entry.appearance_id).map(|next| (*key, next)));
    match shown {
        Some((key, next)) => {
            transform(map, key, next);
        }
        None => {
            map.facts.create_movement_item(at, row.first, 0, || true);
        }
    }
}

#[cfg(test)]
#[path = "tile_mechanics_tests.rs"]
mod tests;
