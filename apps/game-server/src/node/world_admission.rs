//! The World admission effect and its session-holder fence. Callers own the
//! operation authority, preview binding, expiry, receipt and final commit.
use super::uuid_text;
use crate::foundation::WorldId;
use oteryn_admin_contracts::WorldState;
use sqlx::{PgConnection, PgTransaction};

#[derive(Debug)]
pub(crate) enum AdmissionError {
    Read(sqlx::Error),
    RevisionMismatch,
    InvalidStoredState,
    TooManySessions,
    Write(sqlx::Error),
    ChangedSession,
}

pub(crate) struct AdmissionFence<'tx, 'db> {
    tx: &'tx mut PgTransaction<'db>,
}

impl<'tx, 'db> AdmissionFence<'tx, 'db> {
    /// Match the admission relation lock order. A join, transfer, reconnect or
    /// logout cannot cross this fence until the caller's transaction ends.
    pub(crate) async fn lock(tx: &'tx mut PgTransaction<'db>) -> Result<Self, sqlx::Error> {
        sqlx::query(
            "LOCK TABLE game_durability_admission_account_guards, game_durability_admission_character_guards,
                        game_durability_reconnect_sessions IN SHARE ROW EXCLUSIVE MODE NOWAIT",
        )
        .execute(&mut **tx)
        .await?;
        Ok(Self { tx })
    }

    pub(crate) fn connection(&mut self) -> &mut PgConnection {
        self.tx
    }

    /// Read the effect inputs after the caller checks current scope custody.
    pub(crate) async fn inspect(
        self,
        world: WorldId,
        expected_revision: Option<&str>,
        fence_sessions: bool,
    ) -> Result<WorldAdmission<'tx, 'db>, AdmissionError> {
        let tx = self.tx;
        let world = uuid_text(world.as_bytes());
        let previous: Option<(String, String)> = sqlx::query_as(
            "SELECT state,revision::text FROM admin_world_admission WHERE world_id = $1::text::uuid",
        )
        .bind(&world)
        .fetch_optional(&mut **tx)
        .await
        .map_err(AdmissionError::Read)?;
        if let Some(expected) = expected_revision
            && previous.as_ref().map_or("0", |(_, revision)| revision) != expected
        {
            return Err(AdmissionError::RevisionMismatch);
        }
        let (previous_state, previous_revision) = match previous {
            None => (WorldState::Open, None),
            Some((state, revision)) => {
                let state = serde_json::from_value(serde_json::Value::String(state))
                    .map_err(|_| AdmissionError::InvalidStoredState)?;
                (state, Some(revision))
            }
        };
        let sessions: Vec<(String, String)> = if fence_sessions {
            sqlx::query_as(
                "SELECT r.game_session_id::text,r.current_generation::text
                 FROM game_durability_admission_character_guards c
                 JOIN game_durability_reconnect_sessions r ON r.game_session_id = c.holder_game_session_id
                 JOIN game_durability_admission_account_guards a ON a.account_id = c.account_id
                   AND a.holder_game_session_id = c.holder_game_session_id AND a.presence_character_id = c.character_id
                 WHERE c.world_id = $1::text::uuid AND r.world_id = c.world_id
                   AND r.character_id = c.character_id AND r.account_id = c.account_id
                   AND r.character_lease_generation = c.lease_generation
                   AND r.session_state IN (1,2) AND NOT r.security_revoked
                 ORDER BY r.game_session_id LIMIT 1025",
            )
            .bind(&world)
            .fetch_all(&mut **tx)
            .await
            .map_err(AdmissionError::Read)?
        } else {
            Vec::new()
        };
        if sessions.len() > 1024 {
            return Err(AdmissionError::TooManySessions);
        }
        Ok(WorldAdmission {
            tx,
            world,
            previous_state,
            previous_revision,
            sessions,
        })
    }
}

pub(crate) struct WorldAdmission<'tx, 'db> {
    tx: &'tx mut PgTransaction<'db>,
    world: String,
    previous_state: WorldState,
    previous_revision: Option<String>,
    sessions: Vec<(String, String)>,
}

impl WorldAdmission<'_, '_> {
    pub(crate) fn connection(&mut self) -> &mut PgConnection {
        self.tx
    }

    pub(crate) fn previous_state(&self) -> WorldState {
        self.previous_state
    }

    pub(crate) fn previous_revision(&self) -> Option<&str> {
        self.previous_revision.as_deref()
    }

    pub(crate) fn sessions(&self) -> &[(String, String)] {
        &self.sessions
    }
}

/// Apply the observed change in the same transaction that captured the
/// holders. The caller must roll back on error and append the durable receipt
/// before commit. The relation fence protects the captured generations.
pub(crate) async fn set_world_admission(
    admission: WorldAdmission<'_, '_>,
    state: WorldState,
    revision: &str,
) -> Result<(), AdmissionError> {
    let WorldAdmission {
        tx,
        world,
        sessions,
        ..
    } = admission;
    let state = match state {
        WorldState::Open => "open",
        WorldState::Closed => "closed",
        WorldState::Maintenance => "maintenance",
    };
    sqlx::query(
        "INSERT INTO admin_world_admission(world_id,state,revision) VALUES($1::text::uuid,$2,$3::text::uuid)
         ON CONFLICT(world_id) DO UPDATE SET state = EXCLUDED.state, revision = EXCLUDED.revision",
    )
    .bind(world)
    .bind(state)
    .bind(revision)
    .execute(&mut **tx)
    .await
    .map_err(AdmissionError::Write)?;
    if !sessions.is_empty() {
        let session_ids: Vec<_> = sessions.into_iter().map(|(id, _)| id).collect();
        let changed = sqlx::query(
            "UPDATE game_durability_reconnect_sessions SET security_revoked = true
             WHERE game_session_id = ANY($1::text[]::uuid[])",
        )
        .bind(&session_ids)
        .execute(&mut **tx)
        .await
        .map_err(AdmissionError::Write)?;
        if changed.rows_affected() != session_ids.len() as u64 {
            return Err(AdmissionError::ChangedSession);
        }
    }
    Ok(())
}
