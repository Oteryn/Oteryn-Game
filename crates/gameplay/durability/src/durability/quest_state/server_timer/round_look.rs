//! Which players of one clock round have an expired quest lease, read for all of them at once.
use super::*;
use sqlx::types::Uuid;
use std::collections::HashSet;

impl DurabilityRoot {
    /// The listed sessions with an expired lease. `None`: a read connection did not answer, so
    /// each player has to be asked.
    pub async fn sessions_with_expired_quest_timers(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        sessions: &[GameSessionId],
    ) -> Option<HashSet<GameSessionId>> {
        if !self.has_read_connections() {
            return None;
        }
        let recovery = authority.record_for(self).ok()?;
        let asked: Vec<Uuid> = sessions
            .iter()
            .map(|session| Uuid::from_bytes(*session.as_bytes()))
            .collect();
        self.run_look_once(recovery, move |tx| {
            Box::pin(async move {
                let expired: Vec<Uuid> = sqlx::query_scalar(EXPIRED_LEASES)
                    .bind(asked)
                    .fetch_all(&mut **tx)
                    .await?;
                expired
                    .iter()
                    .map(|session| {
                        GameSessionId::decode(session.as_bytes())
                            .map_err(|_| DurabilityError::InvalidStoredState)
                    })
                    .collect::<StoredResult<HashSet<_>>>()
            })
        })
        .await
        .ok()
    }
}
