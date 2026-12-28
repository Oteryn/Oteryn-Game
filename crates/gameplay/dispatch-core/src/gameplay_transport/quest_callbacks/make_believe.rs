//! Advance the character's supply voyage through the live Channel movement owner.

use super::*;
use oteryn_gameplay_quests::quest::make_believe::gong;
use oteryn_gameplay_quests::quest::make_believe::gong::Colour;
use oteryn_gameplay_quests::quest::make_believe::gong::LENGTH;
use oteryn_gameplay_quests::quest::make_believe::gong::PULSE_INTERVAL_US;
use std::collections::BTreeMap;

pub fn ship_hold() -> MovementLocalPosition {
    let (x, y, floor) = VOYAGE.ship_hold;
    MovementLocalPosition { x, y, floor }
}

pub fn salgadora() -> MovementLocalPosition {
    let (x, y, floor) = VOYAGE.salgadora;
    MovementLocalPosition { x, y, floor }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Voyage<'a> {
    pub arrival: &'a str,
    pub story: &'a str,
    pub storehouse: &'a str,
    pub departed_at: &'a str,
    pub voyage_seconds: i64,
    pub ship_hold: (i32, i32, i16),
    pub salgadora: (i32, i32, i16),
    pub story_stage: i64,
    pub storehouse_stage: i64,
    pub gong_x: i32,
    pub gong_y: i32,
    pub gong_floor: i16,
    pub gong_radius: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static VOYAGE: std::sync::LazyLock<Voyage<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/make-believe-voyage.json"
    ))
    .expect("invalid make-believe-voyage content")
});

#[test]
fn loads_voyage() {
    assert!(VOYAGE.ship_hold != VOYAGE.salgadora);
}

pub const CARGO_CRATE_DISGUISE: &str =
    "oteryn:quest-callback/authored-make-believe/storehouse-crate";

#[derive(Default)]
pub struct GongPulses {
    pub playing: BTreeMap<GameSessionId, Demonstration>,
}

pub struct Demonstration {
    pub actor: ExactActorRef,
    sequence: [Colour; LENGTH],
    next: usize,
    due: u64,
}

impl GongPulses {
    pub fn next_due_us(&self) -> Option<u64> {
        self.playing.values().map(|active| active.due).min()
    }

    pub fn start(&mut self, actor: ExactActorRef, session: GameSessionId, pattern: i64, now: u64) {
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

    pub fn show_due(
        &mut self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        now: u64,
    ) {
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
