//! Keeps the wards of the `harm_ward` creatures at the players that may hurt them now. All of it
//! is Channel memory: the worn items and the tracks are the copies that the Channel holds anyway.

use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_quests::quest::harm_wards;
use oteryn_gameplay_quests::quest::harm_wards::{Bearer, HarmWard};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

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

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Called by the source owner cycle, once in a second, bounded by the players near the
    /// warded creatures.
    pub async fn refresh_harm_wards(&self) {
        let rows = harm_wards::rows();
        let now = self.owner_now().get();
        let due = &self.states.quest_callbacks.harm_wards_due_us;
        if rows.is_empty() || now < due.load(Ordering::Relaxed) {
            return;
        }
        due.store(now.saturating_add(EVERY_US), Ordering::Relaxed);
        let clock_s = self
            .host
            .world_clock_utc_ms()
            .and_then(|now| i64::try_from(now / 1_000).ok());
        let mut runtime = self.runtime.lock().await;
        for row in rows {
            for creature in runtime.live_creatures_with_key(|key| key == row.creature) {
                let Ok(at) = runtime.read_actor_position(creature) else {
                    continue;
                };
                let at = at.position();
                let players = runtime
                    .positioned_players_near(at, REACH, false)
                    .unwrap_or_default();
                let passing: Vec<_> = players
                    .into_iter()
                    .filter(|(_, stands, _)| stands.position().floor == at.floor)
                    .filter_map(|(player, _, session)| {
                        let character = runtime
                            .bound_attacker_lease(player, session)
                            .ok()?
                            .character_id();
                        let passes = self
                            .harm_ward_lets(row, session, clock_s)
                            // The copy is away for a moment after a change of the equipment.
                            .unwrap_or_else(|| runtime.passes_harm_ward(creature, character));
                        passes.then_some(character)
                    })
                    .collect();
                // Refused only for a creature that is gone.
                let _ = runtime.set_harm_ward(creature, &passing);
            }
        }
    }
}
