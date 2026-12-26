//! Core part of `gameplay_transport::monster_ai_cycle::companion::welter`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::Digest;
use super::*;
use oteryn_gameplay_encounters::bosses::the_welter::native_owner::WelterConsumeLedger;

pub const WELTER: &str = "oteryn:creature.the_welter";

pub const EGG: &str = "oteryn:creature.egg";

/// Its defences are due every two seconds.
const DEFENCE_US: u64 = 2_000_000;

pub const HATCH_US: u64 = 10_000_000;

/// How long an egg waits that found no room for its spawn.
pub const HATCH_RETRY_US: u64 = 1_000_000;

/// When each Welter defends itself next and when each egg hatches. Only these have an entry.
#[derive(Debug, Default)]
pub struct WelterBrood {
    pub welters: BTreeMap<u32, (ExactActorRef, u64)>,
    pub eggs: BTreeMap<u32, (ExactActorRef, u64)>,
    pub devoured: WelterConsumeLedger,
}

impl WelterBrood {
    /// Notes the thinks of this turn; the Welters whose defences are due.
    pub fn due(
        &mut self,
        runtime: &ChannelRuntimeV1,
        thought: &[ExactActorRef],
        now: u64,
    ) -> Vec<ExactActorRef> {
        for held in [&mut self.welters, &mut self.eggs] {
            held.retain(|_, (actor, _)| runtime.contains_live_creature(*actor));
        }
        let mut due = Vec::new();
        for actor in thought {
            if runtime.matches_live_creature_identity(*actor, WELTER.as_bytes()) {
                let (_, next) = self
                    .welters
                    .entry(actor.actor_local_id())
                    .or_insert((*actor, now.saturating_add(DEFENCE_US)));
                if now >= *next {
                    *next = now.saturating_add(DEFENCE_US);
                    due.push(*actor);
                }
            } else if runtime.matches_live_creature_identity(*actor, EGG.as_bytes()) {
                self.eggs
                    .entry(actor.actor_local_id())
                    .or_insert((*actor, now.saturating_add(HATCH_US)));
            }
        }
        due
    }

    pub fn take_hatching(&mut self, now: u64) -> Vec<ExactActorRef> {
        let hatching = self
            .eggs
            .values()
            .filter(|(_, at)| now >= *at)
            .map(|(actor, _)| *actor)
            .collect::<Vec<_>>();
        self.eggs.retain(|_, (_, at)| now < *at);
        hatching
    }

    /// Keeps an egg whose spawn found no room.
    pub fn hatch_later(&mut self, egg: ExactActorRef, now: u64) {
        self.eggs.insert(
            egg.actor_local_id(),
            (egg, now.saturating_add(HATCH_RETRY_US)),
        );
    }
}
