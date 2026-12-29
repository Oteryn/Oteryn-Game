//! The account loyalty of the players of one clock round, read for all of them at once.
use super::super::character_authority::ReconciledCharacterAuthority;
use super::super::{DurabilityError, DurabilityRoot};
use super::CombatLoyaltyProjection;
use crate::foundation::GameSessionId;
use sqlx::Row;
use sqlx::postgres::PgRow;
use sqlx::types::Uuid;
use std::collections::HashMap;

const LOYALTIES: &str = "SELECT s.game_session_id AS session, l.loyalty_points AS points, \
      l.platform_revision AS revision \
    FROM unnest($1::uuid[]) AS asked(id) \
    JOIN game_durability_reconnect_sessions s ON s.game_session_id=asked.id \
    JOIN game_character_roots r ON r.character_id=s.character_id \
    JOIN game_account_loyalty_projections l ON l.account_id=r.account_id";

fn loyalty(row: &PgRow) -> Result<(GameSessionId, CombatLoyaltyProjection), DurabilityError> {
    let session = GameSessionId::decode(row.try_get::<Uuid, _>("session")?.as_bytes())
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let points = u32::try_from(row.try_get::<i64, _>("points")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let platform_revision = u64::try_from(row.try_get::<i64, _>("revision")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok((
        session,
        CombatLoyaltyProjection {
            points,
            platform_revision,
        },
    ))
}

impl DurabilityRoot {
    /// The projection of each listed session whose account has one. `None`: a read connection
    /// did not answer, so each player has to be read alone.
    pub async fn read_combat_loyalties(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        sessions: &[GameSessionId],
    ) -> Option<HashMap<GameSessionId, CombatLoyaltyProjection>> {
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
                let rows = sqlx::query(LOYALTIES)
                    .bind(asked)
                    .fetch_all(&mut **tx)
                    .await?;
                rows.iter()
                    .map(loyalty)
                    .collect::<Result<HashMap<_, _>, DurabilityError>>()
            })
        })
        .await
        .ok()
    }
}
