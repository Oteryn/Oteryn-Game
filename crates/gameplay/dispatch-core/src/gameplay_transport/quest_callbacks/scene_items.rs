//! Core part of `gameplay_transport::quest_callbacks::scene_items`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod movement;

use super::*;
use crate::durability::item_loop_move::LoopMoveRequest;
use crate::map::view::EntryFacts;
use std::collections::HashMap;
use std::sync::Mutex;

pub type SceneKey = ([u8; 32], u64, u64);

#[derive(Clone)]
pub struct SceneReceiptIntent {
    pub character: crate::domain::CharacterId,
    pub original_use: Option<CommandRef>,
    pub command: CommandRef,
    pub request: LoopMoveRequest,
    pub ground_arrival: Option<movement::GroundSceneArrival>,
    pub opening: Option<SceneOpening>,
}

#[derive(Clone)]
pub struct SceneOpening {
    pub callback: String,
    pub revision: u64,
    pub after: EntryFacts,
    pub generation: u64,
}

#[derive(Default)]
pub struct SceneItemReceipts(pub Mutex<HashMap<SceneKey, (SceneReceiptIntent, bool)>>);

pub struct SceneReceiptAttempt<'a> {
    receipts: &'a SceneItemReceipts,
    pub key: SceneKey,
    pub intent: SceneReceiptIntent,
    pub settled: bool,
}

impl Drop for SceneReceiptAttempt<'_> {
    fn drop(&mut self) {
        let mut records = self
            .receipts
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.settled {
            records.remove(&self.key);
        } else if let Some((_, busy)) = records.get_mut(&self.key) {
            *busy = false;
        }
    }
}

impl SceneItemReceipts {
    pub fn has_session(&self, session: GameSessionId) -> bool {
        self.0.lock().map_or(true, |records| {
            records
                .values()
                .any(|(intent, _)| intent.command.game_session_id() == session)
        })
    }

    /// Reserve one writer or receipt reader for this placement. Cancellation
    /// leaves the exact batch receipt available for the next caller.
    pub fn claim(
        &self,
        key: SceneKey,
        new: Option<SceneReceiptIntent>,
    ) -> Result<Option<SceneReceiptAttempt<'_>>, ()> {
        use std::collections::hash_map::Entry;
        let mut records = self.0.lock().map_err(|_| ())?;
        let intent = match (records.entry(key), new) {
            (Entry::Vacant(entry), Some(intent)) => {
                entry.insert((intent.clone(), true));
                intent
            }
            (Entry::Occupied(mut entry), None) if !entry.get().1 => {
                let (intent, busy) = entry.get_mut();
                *busy = true;
                intent.clone()
            }
            (Entry::Vacant(_), None) => return Ok(None),
            _ => return Err(()),
        };
        Ok(Some(SceneReceiptAttempt {
            receipts: self,
            key,
            intent,
            settled: false,
        }))
    }
}
