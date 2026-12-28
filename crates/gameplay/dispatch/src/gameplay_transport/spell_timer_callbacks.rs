//! Delayed source callbacks read fresh real caster owners before the due owner turn.
use super::super::ComposedFreshAdmission;
use crate::spell::delayed_execution::{Error, FireReport};
#[path = "spell_strike_callbacks.rs"]
mod strikes;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn drain_native_ai_timers(
        &self,
    ) -> Result<FireReport, Error> {
        self.combat().drain_native_ai_timers().await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "spell_timer_callbacks_tests.rs"]
mod tests;
