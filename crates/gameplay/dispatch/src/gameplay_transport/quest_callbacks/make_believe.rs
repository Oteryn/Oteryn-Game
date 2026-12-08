//! Advance the character's supply voyage through the live Channel movement owner.
use super::*;
use crate::map::floor::{self, BundleDoors};

pub(in crate::gameplay_transport) const CARGO_CRATE_DISGUISE: &str =
    "oteryn:quest-callback/authored-make-believe/storehouse-crate";

const SHIP_HOLD: MovementLocalPosition = MovementLocalPosition {
    x: 34011,
    y: 32475,
    floor: 6,
};
const SALGADORA: MovementLocalPosition = MovementLocalPosition {
    x: 34010,
    y: 32476,
    floor: 6,
};
const STORY: &str = "oteryn:quest-progress/make-believe/story";
const STOREHOUSE: &str = "oteryn:quest-progress/make-believe/storehouse";
const DEPARTED_AT: &str = "oteryn:quest-progress/make-believe/departed-at";
const VOYAGE_SECONDS: i64 = 6;
const ARRIVALS_PER_TURN: usize = 4;

impl ComposedFreshAdmission<'_, '_, '_> {
    fn make_believe_departure(&self, session: GameSessionId) -> Option<i64> {
        let sessions = self.states.quest_sessions.lock().ok()?;
        let state = sessions.get(&session)?.copy.as_ref()?;
        let tracks = state.tracks();
        if tracks.get(STORY) != Some(&2) || tracks.get(STOREHOUSE) != Some(&1) {
            return None;
        }
        tracks.get(DEPARTED_AT).copied().filter(|&stamp| stamp > 0)
    }

    pub(in crate::gameplay_transport) fn make_believe_awaits_arrival(
        &self,
        session: GameSessionId,
        at: MovementLocalPosition,
    ) -> bool {
        at == SHIP_HOLD && self.make_believe_departure(session).is_some()
    }

    pub(in crate::gameplay_transport) async fn drain_make_believe_arrivals(&self) {
        let Some(map) = self.bundle_map() else { return };
        let sailors: Vec<_> = {
            let runtime = self.runtime.lock().await;
            let Ok(census) = runtime.positioned_actor_census() else {
                return;
            };
            census
                .into_iter()
                .filter_map(|(actor, at, session)| {
                    if at.position() != SHIP_HOLD {
                        return None;
                    }
                    let session = session?;
                    let departed = self.make_believe_departure(session)?;
                    Some((actor, session, departed))
                })
                .collect()
        };
        if sailors.is_empty() {
            return;
        }
        let Ok(now) = self.root.quest_clock_seconds().await else {
            return;
        };
        for (actor, session, departed) in sailors
            .into_iter()
            .filter(|&(_, _, stamp)| now.saturating_sub(stamp) >= VOYAGE_SECONDS)
            .take(ARRIVALS_PER_TURN)
        {
            let Some((permit, optional_pvp)) = self
                .command_special_movement_policy(actor, session, false)
                .await
            else {
                continue;
            };
            let (mut runtime, mut states) = self.quest_turn_with(&self.states.spell_states).await;
            let Ok(before) = runtime.read_actor_position(actor) else {
                continue;
            };
            if before.position() != SHIP_HOLD
                || self.make_believe_departure(session) != Some(departed)
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, session)
                || permit
                    .check_scope(runtime.binding().runtime_scope())
                    .is_err()
            {
                continue;
            }
            let doors = BundleDoors(&map.facts);
            let pz_blocked =
                super::super::pvp_live::pz_blocked(&states, actor, session, self.owner_now());
            let Ok(proof) = floor::prepare_quest_callback_teleport(
                &runtime,
                &self.movement_cells,
                actor,
                session,
                before,
                SALGADORA,
                pz_blocked,
                &doors,
            ) else {
                continue;
            };
            if let Ok(after) = runtime.commit_source_step_and_project(proof, || true) {
                self.publish_scene_positions(
                    &mut runtime,
                    &mut states,
                    map,
                    optional_pvp,
                    [((actor, Some(session), before), after)],
                );
                self.states
                    .chat
                    .push_quest_feedback(session, "The supply ship has arrived in Salgadora.");
            }
        }
    }
}

use oteryn_gameplay_quests::quest::make_believe::gong::{self, Colour, LENGTH, PULSE_INTERVAL_US};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct GongPulses {
    playing: BTreeMap<GameSessionId, Demonstration>,
}

struct Demonstration {
    actor: ExactActorRef,
    sequence: [Colour; LENGTH],
    next: usize,
    due: u64,
}

impl GongPulses {
    pub(super) fn next_due_us(&self) -> Option<u64> {
        self.playing.values().map(|active| active.due).min()
    }

    fn start(&mut self, actor: ExactActorRef, session: GameSessionId, pattern: i64, now: u64) {
        let Some(sequence) = gong::order(pattern) else {
            return;
        };
        self.playing.insert(
            session,
            Demonstration {
                actor,
                sequence,
                next: 0,
                due: now,
            },
        );
    }

    fn show_due(&mut self, runtime: &ChannelRuntimeV1, states: &mut ChannelSpellStates, now: u64) {
        self.playing.retain(|&session, active| {
            if !runtime
                .player_control_facts(active.actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
                || states.is_dead(active.actor)
                || !runtime.read_actor_position(active.actor).is_ok_and(|at| {
                    let at = at.position();
                    at.floor == 8 && at.x.abs_diff(34091) <= 7 && at.y.abs_diff(32367) <= 7
                })
            {
                return false;
            }
            if now < active.due {
                return true;
            }
            let colour = active.sequence[active.next];
            let cue = match colour {
                Colour::Red => 14,
                Colour::Blue => 13,
                Colour::Green => 15,
            };
            states.sounds.record_item_effect(
                runtime,
                active.actor,
                local(colour.position()),
                cue,
                true,
            );
            active.next += 1;
            active.due = now.saturating_add(PULSE_INTERVAL_US);
            active.next < LENGTH
        });
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn start_recifar_gong(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        pattern: i64,
    ) {
        if let Ok(mut pulses) = self.states.quest_callbacks.gong.lock() {
            let now = self.owner_now().get();
            pulses.start(actor, session, pattern, now);
            pulses.show_due(runtime, states, now);
            states.owner_wake.notify_one();
        }
    }

    pub(in crate::gameplay_transport) async fn drain_recifar_gong(&self) {
        if !self
            .states
            .quest_callbacks
            .gong
            .lock()
            .is_ok_and(|pulses| !pulses.playing.is_empty())
        {
            return;
        }
        let (runtime, mut states) = self.lock_callback_guards().await;
        if let Ok(mut pulses) = self.states.quest_callbacks.gong.lock() {
            pulses.show_due(&runtime, &mut states, self.owner_now().get());
        }
    }
}
