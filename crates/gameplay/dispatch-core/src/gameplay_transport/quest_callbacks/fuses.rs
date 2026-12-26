//! Core part of `gameplay_transport::quest_callbacks::fuses`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use std::collections::BTreeMap;

const MAX_FUSES: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Burning,
    Lit,
    /// The item is gone and its player still gets the credit of this row.
    Owed {
        room: String,
        tries: u8,
    },
}

#[derive(Clone)]
pub struct Fuse {
    pub row: String,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub command: CommandRef,
    pub stage: Stage,
    pub due_us: u64,
}

/// By the key of the item on the map.
#[derive(Default)]
pub struct Fuses(pub BTreeMap<u64, Fuse>);

impl Fuses {
    /// Crystal actions_lever_barrel.lua:134: a player has one item at a time.
    pub fn accepts(&self, session: GameSessionId) -> bool {
        self.0.len() < MAX_FUSES
            && !self
                .0
                .values()
                .any(|fuse| fuse.session == session && !matches!(fuse.stage, Stage::Owed { .. }))
    }

    pub fn due(&self, now_us: u64) -> Vec<(u64, Fuse)> {
        self.0
            .iter()
            .filter(|(_, fuse)| fuse.due_us <= now_us)
            .map(|(key, fuse)| (*key, fuse.clone()))
            .collect()
    }

    pub fn next(&mut self, key: u64, stage: Option<Stage>, due_us: u64) {
        match (stage, self.0.get_mut(&key)) {
            (Some(stage), Some(fuse)) => {
                fuse.stage = stage;
                fuse.due_us = due_us;
            }
            _ => {
                self.0.remove(&key);
            }
        }
    }
}

impl PendingCallbacks {
    /// Whether the players may push this item.
    pub fn is_burning(&self, key: u64) -> bool {
        self.fuses.lock().is_ok_and(|fuses| {
            fuses
                .0
                .get(&key)
                .is_some_and(|fuse| !matches!(fuse.stage, Stage::Owed { .. }))
        })
    }

    /// The next item or script step of a quest.
    pub fn next_fuse_due_us(&self) -> Option<u64> {
        let fuses = self.fuses.lock().ok()?;
        let burning = fuses.0.values().map(|fuse| fuse.due_us).min();
        burning.into_iter().chain(self.next_script_due_us()).min()
    }
}
