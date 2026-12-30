//! Exact spawns own their successors. Separate branches may be at different depths.
use super::{ExactActorRef, Run, after_ms};

#[derive(Clone, Copy)]
pub struct Slot {
    pub wave: usize,
    pub index: usize,
}

#[derive(Default)]
pub struct Reactions {
    pub live: Vec<(ExactActorRef, Slot)>,
    pub pending: Vec<(u64, Slot)>,
}

impl Run {
    pub fn bind_slot(&mut self, actor: ExactActorRef, slot: Slot) {
        let wave = &self.trial.waves[slot.wave];
        if wave.respawn_ms.is_some() || wave.children_per_death.is_some() {
            self.reactions.live.push((actor, slot));
        }
    }

    /// Return true while the wave still has descendants or overdue replacements.
    pub(super) fn react(&mut self, actor: ExactActorRef, now: u64) -> bool {
        let state = &mut self.reactions;
        if let Some(i) = state.live.iter().position(|(id, _)| *id == actor) {
            let (_, slot) = state.live.swap_remove(i);
            let wave = &self.trial.waves[slot.wave];
            if let Some(window) = wave.respawn_ms {
                if self.required.is_empty() && state.pending.iter().all(|(due, _)| now < *due) {
                    state.pending.clear();
                } else {
                    state.pending.push((after_ms(now, window), slot));
                }
            }
            if let Some(count) = wave.children_per_death {
                let start = slot.index * count;
                for index in start..start + count {
                    state.pending.push((
                        now,
                        Slot {
                            wave: slot.wave + 1,
                            index,
                        },
                    ));
                }
            }
        }
        !state.pending.is_empty()
    }
}
