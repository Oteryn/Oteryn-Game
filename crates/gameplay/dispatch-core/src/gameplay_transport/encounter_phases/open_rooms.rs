//! Core part of `gameplay_transport::encounter_phases::open_rooms`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Deaths kept between two ticks; the first one of a place is enough to start its fight.
pub const MAX_OMENS: usize = 64;

/// The deaths that a row waits for.
#[derive(Default, Debug)]
pub struct Omens {
    pub watched: OnceLock<Vec<&'static str>>,
    pub seen: Mutex<Vec<(&'static str, MovementLocalPosition)>>,
    pub hurt: Mutex<BTreeMap<u64, Vec<Hurt>>>,
}

/// A creature whose wounds may begin a fight.
#[derive(Debug)]
pub struct Hurt {
    pub actor: ExactActorRef,
    pub health: i64,
    /// It began the fight once and never will again.
    pub spent: bool,
}

impl Registry {
    /// See every committed death. A summon leaves no corpse of its own, so the fight that
    /// it joined learns of it here.
    pub fn note_death(&self, runtime: &ChannelRuntimeV1, actor: ExactActorRef, now_us: u64) {
        let Ok(snapshot) = runtime.companion_snapshot_including_dead(actor) else {
            return;
        };
        let watched = self.omens.watched.get().and_then(|names| {
            names
                .iter()
                .find(|name| **name == snapshot.state.policy.definition_key)
        });
        if let Some(name) = watched
            && let Ok(mut seen) = self.omens.seen.lock()
            && seen.len() < MAX_OMENS
        {
            seen.push((*name, snapshot.position));
        }
        if snapshot.state.master.is_none() {
            return;
        }
        let Ok(mut active) = self.active.lock() else {
            return;
        };
        for phase in active.iter_mut() {
            if let Fight::BossRoom(fight) = &mut phase.fight
                && fight.contains(actor)
            {
                fight.projected_death(actor, snapshot.position, now_us);
                return;
            }
        }
    }

    pub fn runs(&self, key: u64) -> bool {
        self.active
            .lock()
            .map_or(true, |active| active.iter().any(|phase| phase.key == key))
    }
}
