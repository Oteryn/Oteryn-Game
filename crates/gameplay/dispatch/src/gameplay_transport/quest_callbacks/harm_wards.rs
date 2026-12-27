//! Keeps the wards of the `harm_ward` creatures at the players that may hurt them now. All of it
//! is Channel memory: the worn items and the tracks are the copies that the Channel holds anyway.
use super::*;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::harm_wards::{
    EVERY_US, REACH,
};
use oteryn_gameplay_quests::quest::harm_wards;
use oteryn_gameplay_quests::quest::harm_wards::HarmWard;
use std::sync::atomic::Ordering;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Called by the source owner cycle, once in a second, bounded by the players near the
    /// warded creatures.
    pub(super) async fn refresh_harm_wards(&self) {
        let rows = harm_wards::rows();
        let now = self.owner_now().get();
        let due = &self.states.quest_callbacks.harm_wards_due_us;
        if rows.is_empty() || now < due.load(Ordering::Relaxed) {
            return;
        }
        due.store(now.saturating_add(EVERY_US), Ordering::Relaxed);
        let clock_s =
            crate::gameplay_transport::connection::FreshAdmissionAuthority::world_clock_utc_ms(
                self,
            )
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

    fn harm_ward_lets(
        &self,
        row: &HarmWard,
        session: GameSessionId,
        clock_s: Option<i64>,
    ) -> Option<bool> {
        self.quests().harm_ward_lets(row, session, clock_s)
    }
}
