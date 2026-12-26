//! What the visibility timers of every player ask, answered from one read for the whole
//! Channel: the guilds once per second, staff enforcement in every visibility round. Only a hint: a caller without a fresh, matching answer reads as before.
use super::ComposedFreshAdmission;
use crate::durability::DurabilityError;
use crate::durability::owner_watch::enforcement_changes;
use crate::foundation::{GameSessionId, WorldId};
use std::time::Duration;
use tokio::time::Instant;

/// Shorter than [`ORDINARY_FOR`] by the time a read may take before players read for themselves.
pub(super) const ORDINARY_EVERY: Duration = Duration::from_millis(200);

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Reads the timer facts of every positioned player once. After a failure the last ones
    /// only grow old.
    pub(in crate::gameplay_transport) async fn refresh_timer_facts(
        &self,
        world: WorldId,
    ) -> Result<(), DurabilityError> {
        let sessions = self.positioned_sessions().await?;
        if sessions.is_empty() {
            return Ok(());
        }
        let started = Instant::now();
        let read = self
            .root
            .read_timer_facts(self.character, world, &sessions)
            .await?;
        self.states.owner_copies.install_facts(started, read);
        Ok(())
    }

    /// Asks once for every positioned player whether staff enforcement has anything to say.
    pub(in crate::gameplay_transport) async fn refresh_ordinary(
        &self,
    ) -> Result<(), DurabilityError> {
        let sessions = self.positioned_sessions().await?;
        if sessions.is_empty() {
            return Ok(());
        }
        let (started, changes) = (Instant::now(), enforcement_changes());
        let read = self
            .root
            .read_ordinary_sessions(self.character, &sessions)
            .await?;
        self.states
            .owner_copies
            .install_ordinary(started, changes, read);
        Ok(())
    }

    async fn positioned_sessions(&self) -> Result<Vec<GameSessionId>, DurabilityError> {
        let runtime = self.runtime.lock().await;
        Ok(runtime
            .positioned_melee_player_census()
            .map_err(|_| DurabilityError::Unavailable)?
            .into_iter()
            .map(|(_, _, session)| session)
            .collect())
    }
}
