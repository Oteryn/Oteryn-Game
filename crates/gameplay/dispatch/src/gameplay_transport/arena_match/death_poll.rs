//! M51 silent death/departure consumer on the coalesced creature cadence.
//! Crystal201189f creaturescripts_arena_kill.lua:2-38. The current runtime proves
//! most-damage credit; the existing fenced arena writer persists the victory.
use super::*;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::death_poll::ARENA_POLL_READ_BARRIER;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn drain_arena_matches(&self, now_us: u64) {
        self.quests().drain_arena_matches(now_us).await;
    }
}
