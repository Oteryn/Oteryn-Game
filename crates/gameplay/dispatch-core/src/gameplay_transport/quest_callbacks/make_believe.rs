//! Advance the character's supply voyage through the live Channel movement owner.

use super::*;
use oteryn_gameplay_quests::quest::make_believe::gong;
use oteryn_gameplay_quests::quest::make_believe::gong::Colour;
use oteryn_gameplay_quests::quest::make_believe::gong::LENGTH;
use oteryn_gameplay_quests::quest::make_believe::gong::PULSE_INTERVAL_US;
use std::collections::BTreeMap;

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
