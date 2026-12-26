//! Advance the character's supply voyage through the live Channel movement owner.
use super::*;
use crate::map::floor::{self, BundleDoors};

pub(in crate::gameplay_transport) const CARGO_CRATE_DISGUISE: &str =
    "oteryn:quest-callback/authored-make-believe/storehouse-crate";

fn ship_hold() -> MovementLocalPosition {
    let (x, y, floor) = VOYAGE.ship_hold;
    MovementLocalPosition { x, y, floor }
}
fn salgadora() -> MovementLocalPosition {
    let (x, y, floor) = VOYAGE.salgadora;
    MovementLocalPosition { x, y, floor }
}
const ARRIVALS_PER_TURN: usize = 4;

impl ComposedFreshAdmission<'_, '_, '_> {
    fn make_believe_departure(&self, session: GameSessionId) -> Option<i64> {
        let sessions = self.states.quest_sessions.lock().ok()?;
        let state = sessions.get(&session)?.copy.as_ref()?;
        let tracks = state.tracks();
        if tracks.get(VOYAGE.story) != Some(&VOYAGE.story_stage)
            || tracks.get(VOYAGE.storehouse) != Some(&VOYAGE.storehouse_stage)
        {
            return None;
        }
        tracks
            .get(VOYAGE.departed_at)
            .copied()
            .filter(|&stamp| stamp > 0)
    }

    pub(in crate::gameplay_transport) fn make_believe_awaits_arrival(
        &self,
        session: GameSessionId,
        at: MovementLocalPosition,
    ) -> bool {
        at == ship_hold() && self.make_believe_departure(session).is_some()
    }

    pub(in crate::gameplay_transport) async fn drain_make_believe_arrivals(&self) {
        let Some(map) = self.bundle_map() else { return };
        let sailors: Vec<_> = {
            let runtime = self.runtime.lock().await;
            let Ok(census) = runtime.positioned_player_census() else {
                return;
            };
            census
                .into_iter()
                .filter_map(|(actor, at, session)| {
                    if at.position() != ship_hold() {
                        return None;
                    }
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
            .filter(|&(_, _, stamp)| now.saturating_sub(stamp) >= VOYAGE.voyage_seconds)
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
            if before.position() != ship_hold()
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
                salgadora(),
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
                    at.floor == VOYAGE.gong_floor
                        && at.x.abs_diff(VOYAGE.gong_x) <= VOYAGE.gong_radius
                        && at.y.abs_diff(VOYAGE.gong_y) <= VOYAGE.gong_radius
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Voyage<'a> {
    story: &'a str,
    storehouse: &'a str,
    departed_at: &'a str,
    voyage_seconds: i64,
    ship_hold: (i32, i32, i16),
    salgadora: (i32, i32, i16),
    story_stage: i64,
    storehouse_stage: i64,
    gong_x: i32,
    gong_y: i32,
    gong_floor: i16,
    gong_radius: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static VOYAGE: std::sync::LazyLock<Voyage<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/make-believe-voyage.json"
    ))
    .expect("invalid make-believe-voyage content")
});

#[test]
fn loads_voyage() {
    assert!(VOYAGE.ship_hold != VOYAGE.salgadora);
}
