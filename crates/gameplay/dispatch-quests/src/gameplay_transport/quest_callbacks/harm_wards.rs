//! Keeps the wards of the `harm_ward` creatures at the players that may hurt them now. All of it
//! is Channel memory: the worn items and the tracks are the copies that the Channel holds anyway.

use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_quests::quest::harm_wards::{Bearer, HarmWard};
use std::collections::BTreeMap;

pub const EVERY_US: u64 = 1_000_000;

/// Farther than any attack reaches.
pub const REACH: u16 = 12;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// `None` when the Channel holds no copy to judge by.
    pub fn harm_ward_lets(
        &self,
        row: &HarmWard,
        session: GameSessionId,
        clock_s: Option<i64>,
    ) -> Option<bool> {
        if row.timer.is_some() {
            let sessions = self.states.quest_sessions.lock().ok()?;
            let copy = sessions.get(&session)?.copy.as_ref()?;
            return Some(row.lets(Bearer {
                worn: &[],
                tracks: copy.tracks(),
                clock_s,
            }));
        }
        let worn = self.states.owner_copies.worn(session)?;
        let worn: Vec<&str> = worn
            .equipment()
            .items
            .iter()
            .map(|item| item.definition.production_key.as_str())
            .collect();
        Some(row.lets(Bearer {
            worn: &worn,
            tracks: &BTreeMap::new(),
            clock_s,
        }))
    }
}
