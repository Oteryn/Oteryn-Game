//! What the visibility timers of a Channel ask for every player, read for all of them at once:
//! whether staff enforcement has anything to say, and the guild with its live wars.
//!
//! Each is one bounded READ ONLY statement on the retained-receipt connection, as the proof read
//! is, but apart from it: a failure here costs only these facts, never the proof.
use super::super::character_authority::{ReconciledCharacterAuthority, observe_recovery_fence};
use super::super::db::{DB_PASS_DEADLINE, begin_observation_transaction};
use super::super::{DurabilityError, DurabilityRoot};
use super::number;
use crate::foundation::{GameSessionId, WorldId};
use sqlx::postgres::{PgArguments, PgRow};
use sqlx::query::Query;
use sqlx::types::Uuid;
use sqlx::{Postgres, Row};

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
    pub guild: Option<GuildStanding>,
}

/// One session on which staff enforcement has nothing to say: no ban, no disconnect order, no
/// revocation, no staff flag and no staff group is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrdinarySession {
    pub session: GameSessionId,
    pub character: [u8; 16],
    pub connection_generation: u64,
    /// No mute of this Character is running or waiting to begin.
    pub unmuted: bool,
}

/// The terms are those of `read_staff_live_status`, without its environment and activation
/// filters: a row they would ignore only sends the session to that read.
const ORDINARY: &str = "SELECT s.game_session_id AS session, s.character_id, \
      s.current_generation::text AS connection, \
      NOT EXISTS (SELECT 1 FROM game_platform_enforcement_streams e \
        WHERE e.character_id = s.character_id AND e.profile = 'MUTE' \
          AND e.state IN ('PENDING','ACTIVE') \
          AND e.expires_at_ms > game_platform_enforcement_now_ms()) \
      AND NOT EXISTS (SELECT 1 FROM game_platform_enforcement_streams e \
        WHERE e.character_id = s.character_id AND e.profile = 'STAFF_MUTE' \
          AND e.state = 'ACTIVE' \
          AND e.expires_at_ms > game_platform_enforcement_now_ms()) AS unmuted \
    FROM unnest($1::uuid[]) AS asked(id) \
    JOIN game_durability_reconnect_sessions s ON s.game_session_id = asked.id \
    WHERE s.session_state = 2 \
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
        WHERE sg.character_id = s.character_id)";

const FACTS: &str = concat!(
    "SELECT s.game_session_id AS session, s.character_id, \
      s.current_generation::text AS connection, \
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

fn facts(row: &PgRow) -> Result<TimerFacts, DurabilityError> {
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
    let (session, character, connection_generation) = connection(row)?;
    Ok(TimerFacts {
        session,
        character,
        connection_generation,
        guild,
    })
}

fn connection(row: &PgRow) -> Result<(GameSessionId, [u8; 16], u64), DurabilityError> {
    Ok((
        GameSessionId::decode(row.try_get::<Uuid, _>("session")?.as_bytes())
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        *row.try_get::<Uuid, _>("character_id")?.as_bytes(),
        number(row.try_get("connection")?)?.ok_or(DurabilityError::InvalidStoredState)?,
    ))
}

fn ordinary(row: &PgRow) -> Result<OrdinarySession, DurabilityError> {
    let (session, character, connection_generation) = connection(row)?;
    Ok(OrdinarySession {
        session,
        character,
        connection_generation,
        unmuted: row.try_get("unmuted")?,
    })
}

fn asked(sessions: &[GameSessionId]) -> Vec<Uuid> {
    sessions
        .iter()
        .map(|session| Uuid::from_bytes(*session.as_bytes()))
        .collect()
}

impl DurabilityRoot {
    /// Reads the timer facts of the listed sessions. A session without a row is left out.
    pub async fn read_timer_facts(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        world: WorldId,
        sessions: &[GameSessionId],
    ) -> Result<Vec<TimerFacts>, DurabilityError> {
        let query = sqlx::query(FACTS)
            .bind(asked(sessions))
            .bind(world.as_bytes().to_vec());
        self.observe_timer_rows(authority, query)
            .await?
            .iter()
            .map(facts)
            .collect()
    }

    /// Those of the listed sessions on which staff enforcement has nothing to say.
    pub async fn read_ordinary_sessions(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        sessions: &[GameSessionId],
    ) -> Result<Vec<OrdinarySession>, DurabilityError> {
        let query = sqlx::query(ORDINARY).bind(asked(sessions));
        self.observe_timer_rows(authority, query)
            .await?
            .iter()
            .map(ordinary)
            .collect()
    }

    async fn observe_timer_rows(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        query: Query<'static, Postgres, PgArguments>,
    ) -> Result<Vec<PgRow>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let deadline = tokio::time::Instant::now() + DB_PASS_DEADLINE;
        let pool = self.retained_receipt_publisher_pool()?;
        let mut holder = tokio::time::timeout_at(deadline, pool.acquire())
            .await
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;
        let read = tokio::time::timeout_at(deadline, async {
            let mut tx = begin_observation_transaction(&mut holder, deadline).await?;
            observe_recovery_fence(&mut tx, &recovery).await?;
            let rows = query.fetch_all(&mut *tx).await?;
            tx.rollback().await?;
            Ok::<_, DurabilityError>(rows)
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
