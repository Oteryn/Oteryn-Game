//! Core part of `gameplay_transport::quest_callbacks::encounter::moonsnow`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

const JARACAL: &str = "oteryn:creature.furious_jaracal";

const FLOCK_DELAY_US: u64 = 70_000_000;

const FLOCK_CELLS: [(i32, i32); 8] = [
    (33927, 32761),
    (33931, 32761),
    (33927, 32762),
    (33931, 32762),
    (33926, 32762),
    (33932, 32762),
    (33926, 32763),
    (33932, 32763),
];

pub struct Attempt {
    pub boss: ExactActorRef,
    initial_birds: [ExactActorRef; 2],
    birds_due: u64,
    pub escape_open: bool,
}

impl Attempt {
    pub fn contains_escape_corridor(&self, at: MovementLocalPosition) -> bool {
        self.escape_open
            && at.floor == 9
            && (33928..=33930).contains(&at.x)
            && (32744..=32749).contains(&at.y)
    }

    pub fn new(
        runtime: &mut ChannelRuntimeV1,
        actors: &[ExactActorRef],
        now: u64,
    ) -> Result<Self, crate::foundation::CarrierError> {
        let [boss, first, second] = *actors else {
            return Err(crate::foundation::CarrierError::PlanConflict);
        };
        if ![first, second]
            .iter()
            .all(|actor| runtime.matches_live_creature_identity(*actor, JARACAL.as_bytes()))
        {
            return Err(crate::foundation::CarrierError::CreatureTargetMismatch);
        }
        runtime.arm_moonsnow_magnolia(boss)?;
        Ok(Self {
            boss,
            initial_birds: [first, second],
            birds_due: now.saturating_add(FLOCK_DELAY_US),
            escape_open: false,
        })
    }

    pub fn delay_birds(&mut self, runtime: &ChannelRuntimeV1, now: u64) -> bool {
        if !runtime.moonsnow_first_life(self.boss)
            || self
                .initial_birds
                .iter()
                .any(|actor| runtime.contains_live_creature(*actor))
        {
            return false;
        }
        self.birds_due = now.saturating_add(FLOCK_DELAY_US);
        true
    }

    pub fn bring_birds(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        creatures: &mut Vec<ExactActorRef>,
        now: u64,
    ) -> bool {
        if self.birds_due > now || !runtime.moonsnow_first_life(self.boss) {
            return false;
        }
        self.birds_due = now.saturating_add(FLOCK_DELAY_US);
        creatures.retain(|actor| runtime.contains_live_creature(*actor));
        let living = creatures
            .iter()
            .filter(|actor| runtime.matches_live_creature_identity(**actor, JARACAL.as_bytes()))
            .count();
        let capacity = 4_usize.saturating_sub(living);
        let Ok(policy) = runtime.companion_policy(JARACAL) else {
            return false;
        };
        let life = policy.maximum_health;
        if capacity == 0 || creatures.try_reserve(capacity).is_err() {
            return false;
        }
        let before = creatures.len();
        for (x, y) in FLOCK_CELLS {
            if creatures.len() - before == capacity {
                break;
            }
            let at = MovementLocalPosition { x, y, floor: 9 };
            if runtime.native_summon_cell_free(at)
                && let Ok(actor) = runtime.admit_encounter_actor(JARACAL, life, at)
            {
                if runtime.install_creature_policy(actor, JARACAL).is_ok() {
                    creatures.push(actor);
                } else {
                    let _ = runtime.remove_encounter_actor(actor);
                }
            }
        }
        creatures.len() > before
    }
}
