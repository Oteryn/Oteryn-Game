//! Session-end record (memory design 8.1, part A2): the release record an ordinary session end
//! writes in its own transaction, and the per-Character external revision. A deferred database
//! check records an end that has no release record and no scope or node replacement.

use super::DurabilityError;
use crate::foundation::CharacterId;
use sqlx::{Executor, Postgres, Row, Transaction};

/// Largest Character list one `external_revisions` statement accepts.
pub const EXTERNAL_REVISION_CHARACTERS_MAX: usize = 4096;

/// Who ended the session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SessionRelease {
    Ordinary,
    ChannelSwitch,
    ActivityHandoff,
    HouseEntry,
    HouseExit,
}

impl SessionRelease {
    /// The stored `game_session_releases.released_by`.
    fn released_by(self) -> i16 {
        match self {
            Self::Ordinary => 1,
            Self::ChannelSwitch => 2,
            Self::ActivityHandoff => 3,
            Self::HouseEntry => 4,
            Self::HouseExit => 5,
        }
    }
}

/// Writes the release record of the session being ended, in the ending transaction and under
/// the session row's own lease generation. It does not filter on the session state: bed sleep
/// has already made the row terminal in SQL when the ordinary release gets here.
pub(super) async fn record_session_release(
    tx: &mut Transaction<'_, Postgres>,
    game_session_id: &[u8],
    release: SessionRelease,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO game_session_releases(game_session_id,character_lease_generation,released_by) \
         SELECT game_session_id,character_lease_generation,$2 \
         FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid \
         ON CONFLICT (game_session_id,character_lease_generation) DO NOTHING",
    )
    .bind(game_session_id)
    .bind(release.released_by())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Raises the Character's external revision in the caller's transaction and returns the new
/// value. The row stays locked until that transaction ends.
pub async fn raise_external_revision(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
) -> Result<u64, DurabilityError> {
    let revision: i64 =
        sqlx::query_scalar("SELECT game_raise_character_external_revision(encode($1,'hex')::uuid)")
            .bind(character.as_bytes().as_slice())
            .fetch_one(&mut **tx)
            .await?;
    u64::try_from(revision).map_err(|_| DurabilityError::InvalidStoredState)
}

/// Reads the external revision of each listed Character with one statement, in no particular
/// order. A Character that was never raised reads as zero.
pub async fn external_revisions<'e, E>(
    executor: E,
    characters: &[CharacterId],
) -> Result<Vec<(CharacterId, u64)>, DurabilityError>
where
    E: Executor<'e, Database = Postgres>,
{
    if characters.len() > EXTERNAL_REVISION_CHARACTERS_MAX {
        return Err(DurabilityError::Unavailable);
    }
    let wanted: Vec<Vec<u8>> = characters
        .iter()
        .map(|character| character.as_bytes().to_vec())
        .collect();
    let rows = sqlx::query(
        "SELECT wanted.id, COALESCE(revisions.external_revision, 0) AS external_revision \
         FROM unnest($1::bytea[]) AS wanted(id) \
         LEFT JOIN game_character_external_revisions revisions \
           ON revisions.character_id = encode(wanted.id,'hex')::uuid",
    )
    .bind(wanted)
    .fetch_all(executor)
    .await?;
    rows.into_iter()
        .map(|row| -> Result<(CharacterId, u64), DurabilityError> {
            let id: Vec<u8> = row.try_get("id")?;
            let revision: i64 = row.try_get("external_revision")?;
            Ok((
                CharacterId::decode(&id).map_err(|_| DurabilityError::InvalidStoredState)?,
                u64::try_from(revision).map_err(|_| DurabilityError::InvalidStoredState)?,
            ))
        })
        .collect()
}
