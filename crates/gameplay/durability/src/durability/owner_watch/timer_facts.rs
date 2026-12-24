//! What the visibility timers of a Channel ask for every player, read once per second for all
//! of them: whether staff enforcement has anything to say, and the guild with its live wars.
//!
//! It is one bounded READ ONLY statement on the retained-receipt connection, as the proof read
//! is, but apart from it: a failure here costs only these facts, never the proof.
use super::super::character_authority::{ReconciledCharacterAuthority, observe_recovery_fence};
use super::super::db::{DB_PASS_DEADLINE, begin_observation_transaction};
use super::super::{DurabilityError, DurabilityRoot};
use super::number;
use crate::foundation::{GameSessionId, WorldId};
use sqlx::Row;
use sqlx::types::Uuid;

/// The guild of one Character in the Channel's World.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuildStanding {
    pub guild: [u8; 16],
    /// The other guild of each active war.
    pub enemies: Vec<[u8; 16]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimerFacts {
    pub session: GameSessionId,
    pub character: [u8; 16],
    pub connection_generation: u64,
    /// No ban, no disconnect order, no revocation, no staff flag and no staff group is stored.
    /// Otherwise the enforcement read of the session itself decides.
    pub ordinary: bool,
    pub guild: Option<GuildStanding>,
}

/// The enforcement terms are those of `read_staff_live_status`, without its environment and
/// activation filters: a row they would ignore only sends the session to that read.
const FACTS: &str = concat!(
    "SELECT s.game_session_id AS session, s.character_id, \
      s.current_generation::text AS connection, \
      s.session_state = 2 \
        AND NOT game_admin_enforcement_banned((SELECT r.account_id FROM game_character_roots r \
          WHERE r.character_id = s.character_id), s.character_id) \
        AND NOT EXISTS (SELECT 1 FROM game_staff_disconnects d \
          WHERE d.game_session_id = s.game_session_id \
            OR EXISTS (SELECT 1 FROM game_activity_runtime_returns a \
              WHERE a.destination_game_session_id = s.game_session_id \
                AND a.source_game_session_id = d.game_session_id)) \
        AND NOT game_security_session_revoked(s.game_session_id) \
        AND NOT EXISTS (SELECT 1 FROM game_staff_actor_flags f \
          WHERE f.game_session_id = s.game_session_id) \
        AND NOT EXISTS (SELECT 1 FROM game_staff_character_groups sg \
          WHERE sg.character_id = s.character_id) AS ordinary, \
      guild.guild_id AS guild, guild.enemies AS enemies \
    FROM unnest($1::uuid[]) AS asked(id) \
    JOIN game_durability_reconnect_sessions s ON s.game_session_id = asked.id \
    LEFT JOIN LATERAL (SELECT m.guild_id, ARRAY(SELECT \
          CASE WHEN w.declaring_guild = m.guild_id THEN w.opposing_guild \
            ELSE w.declaring_guild END \
        FROM game_guild_wars w \
        WHERE w.world_id = g.world_id AND ",
    super::super::guild_war::active_war_predicate!(),
    " AND m.guild_id IN (w.declaring_guild, w.opposing_guild)) AS enemies \
      FROM game_guild_members m JOIN game_guilds g USING (guild_id) \
      WHERE m.character_id = s.character_id AND g.state < 4 \
        AND g.world_id = encode($2,'hex')::uuid) guild ON TRUE"
);

fn facts(row: &sqlx::postgres::PgRow) -> Result<TimerFacts, DurabilityError> {
    let guild = row
        .try_get::<Option<Uuid>, _>("guild")?
        .map(|guild| -> Result<_, DurabilityError> {
            Ok(GuildStanding {
                guild: *guild.as_bytes(),
                enemies: row
                    .try_get::<Vec<Uuid>, _>("enemies")?
                    .iter()
                    .map(|enemy| *enemy.as_bytes())
                    .collect(),
            })
        })
        .transpose()?;
    Ok(TimerFacts {
        session: GameSessionId::decode(row.try_get::<Uuid, _>("session")?.as_bytes())
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        character: *row.try_get::<Uuid, _>("character_id")?.as_bytes(),
        connection_generation: number(row.try_get("connection")?)?
            .ok_or(DurabilityError::InvalidStoredState)?,
        ordinary: row.try_get("ordinary")?,
        guild,
    })
}

impl DurabilityRoot {
    /// Reads the timer facts of the listed sessions. A session without a row is left out.
    pub async fn read_timer_facts(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        world: WorldId,
        sessions: &[GameSessionId],
    ) -> Result<Vec<TimerFacts>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let asked: Vec<Uuid> = sessions
            .iter()
            .map(|session| Uuid::from_bytes(*session.as_bytes()))
            .collect();
        let deadline = tokio::time::Instant::now() + DB_PASS_DEADLINE;
        let pool = self.retained_receipt_publisher_pool()?;
        let mut holder = tokio::time::timeout_at(deadline, pool.acquire())
            .await
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;
        let read = tokio::time::timeout_at(deadline, async {
            let mut tx = begin_observation_transaction(&mut holder, deadline).await?;
            observe_recovery_fence(&mut tx, &recovery).await?;
            let rows = sqlx::query(FACTS)
                .bind(asked)
                .bind(world.as_bytes().as_slice())
                .fetch_all(&mut *tx)
                .await?;
            tx.rollback().await?;
            rows.iter()
                .map(facts)
                .collect::<Result<Vec<_>, DurabilityError>>()
        })
        .await;
        match read {
            Ok(read) => read,
            Err(_) => {
                // Never reuse a session that may still be completing a timed-out read.
                holder.close_on_drop();
                Err(DurabilityError::RootPassDeadlineExceeded)
            }
        }
    }
}
