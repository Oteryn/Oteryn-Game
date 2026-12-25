//! Offline Character authority shared by restore preview and the mutation owner.
mod custody;

use super::{
    DurabilityError, DurabilityRoot,
    character_authority::{
        CharacterAuthorityError, ReconciledCharacterAuthority, assert_recovery_fence,
    },
    character_build::DurableBuildState,
    db::{begin_semantic_transaction, commit_semantic_read, try_lock_admission_relations},
};
use crate::domain::{AccountId, CharacterId, CharacterRevision, WorldId};
use sqlx::{Postgres, Row, Transaction};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterRestoreFence {
    pub account: AccountId,
    pub character: CharacterId,
    pub world: WorldId,
    pub revision: CharacterRevision,
    pub recovery_event_id: [u8; 16],
    pub recovery_generation: u64,
    pub session_generation: Option<u64>,
    pub progress: CharacterRestoreProgress,
    pub custody_digest: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterRestoreProgress {
    pub level: u32,
    pub total_experience: u64,
    pub build: DurableBuildState,
}

impl DurabilityRoot {
    pub async fn preview_character_restore_fence(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        world: WorldId,
        character: CharacterId,
        expected_revision: CharacterRevision,
    ) -> Result<CharacterRestoreFence, CharacterAuthorityError> {
        let recovery = authority.record_for(self)?;
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let fence = lock_offline_character(
                        &mut tx,
                        &recovery,
                        world,
                        character,
                        expected_revision,
                    )
                    .await;
                    if fence.is_ok() {
                        commit_semantic_read(tx, deadline).await?;
                    }
                    Ok(fence)
                })
            })
            .await?
    }

    /// Re-read the preview facts from this root's current, fenced transaction.
    pub async fn recheck_character_restore_fence(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        approved: &CharacterRestoreFence,
    ) -> Result<(), CharacterAuthorityError> {
        let current = self
            .preview_character_restore_fence(
                authority,
                approved.world,
                approved.character,
                approved.revision,
            )
            .await?;
        if current != *approved {
            return Err(CharacterAuthorityError::Conflict);
        }
        Ok(())
    }
}

async fn lock_offline_character(
    tx: &mut Transaction<'_, Postgres>,
    recovery: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    world: WorldId,
    character: CharacterId,
    expected_revision: CharacterRevision,
) -> Result<CharacterRestoreFence, CharacterAuthorityError> {
    assert_recovery_fence(tx, recovery).await?;
    try_lock_admission_relations(tx).await?;
    let account: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(account_id)
         FROM game_character_roots
         WHERE character_id = encode($1, 'hex')::uuid AND world_id = encode($2, 'hex')::uuid
           AND lifecycle = 1 AND NOT game_account_closure_detached(character_id)",
    )
    .bind(character.as_bytes().as_slice())
    .bind(world.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await
    .map_err(DurabilityError::from)?;
    let account_bytes: [u8; 16] = account
        .ok_or(CharacterAuthorityError::Rejected)?
        .try_into()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let account =
        AccountId::from_bytes(account_bytes).map_err(|_| DurabilityError::InvalidStoredState)?;
    sqlx::query(
        "SELECT 1 FROM game_character_account_guards
         WHERE account_id = encode($1, 'hex')::uuid FOR UPDATE NOWAIT",
    )
    .bind(account.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await
    .map_err(DurabilityError::from)?;

    let row: Option<(String, Option<String>, bool)> = sqlx::query_as(
        "SELECT r.character_revision::text, c.lease_generation::text,
                (c.character_id IS NOT NULL AND
                 (c.account_id <> r.account_id OR c.world_id <> r.world_id
                  OR NOT c.eligible OR c.holder_game_session_id IS NOT NULL))
                OR EXISTS (
                    SELECT 1 FROM game_durability_admission_account_guards a
                    WHERE a.account_id = r.account_id AND a.presence_character_id = r.character_id
                )
                OR EXISTS (
                    SELECT 1 FROM game_durability_reconnect_sessions s
                    WHERE s.character_id = r.character_id AND s.session_state IN (1, 2)
                )
         FROM game_character_roots r
         LEFT JOIN game_durability_admission_character_guards c USING (character_id)
         WHERE r.character_id = encode($1, 'hex')::uuid AND r.world_id = encode($2, 'hex')::uuid
           AND r.account_id = encode($3, 'hex')::uuid AND r.lifecycle = 1
           AND NOT game_account_closure_detached(r.character_id)
         FOR UPDATE OF r NOWAIT",
    )
    .bind(character.as_bytes().as_slice())
    .bind(world.as_bytes().as_slice())
    .bind(account.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await
    .map_err(DurabilityError::from)?;
    let session_generation = check_offline_revision(
        expected_revision,
        row.ok_or(CharacterAuthorityError::Rejected)?,
    )?;
    Ok(CharacterRestoreFence {
        account,
        character,
        world,
        revision: expected_revision,
        recovery_event_id: recovery.recovery_event_id,
        recovery_generation: recovery.recovery_generation,
        session_generation,
        progress: read_progress(tx, character, expected_revision).await?,
        custody_digest: custody::read(tx, character, world).await?,
    })
}

async fn read_progress(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    revision: CharacterRevision,
) -> Result<CharacterRestoreProgress, CharacterAuthorityError> {
    let progression: Option<(String, i64, i64)> = sqlx::query_as(
        "SELECT character_revision::text, level, total_experience
         FROM game_character_progression_state WHERE character_id = encode($1, 'hex')::uuid",
    )
    .bind(character.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await
    .map_err(DurabilityError::from)?;
    let (level, total_experience) = match progression {
        Some((stored_revision, level, total_experience))
            if stored_revision.parse::<u64>().ok() == Some(revision.get()) =>
        {
            (
                u32::try_from(level).map_err(|_| DurabilityError::InvalidStoredState)?,
                u64::try_from(total_experience).map_err(|_| DurabilityError::InvalidStoredState)?,
            )
        }
        None if revision.get() == 1 => (1, 0),
        _ => return Err(DurabilityError::InvalidStoredState.into()),
    };
    let row = sqlx::query(concat!(
        "SELECT b.committed_character_revision::text AS revision, b.vocation,
                b.magic_level, b.mana_spent,
                b.fist_level, b.fist_tries, b.club_level, b.club_tries, b.sword_level, b.sword_tries,
                b.axe_level, b.axe_tries, b.distance_level, b.distance_tries, b.shielding_level,
                b.shielding_tries, b.fishing_level, b.fishing_tries, ",
        durable_build_binding_column!(),
        " FROM game_character_build_state b WHERE b.character_id = encode($1, 'hex')::uuid",
    ))
    .bind(character.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await
    .map_err(DurabilityError::from)?;
    let build = if let Some(row) = row {
        let build_revision = row
            .try_get::<String, _>("revision")
            .map_err(DurabilityError::from)?
            .parse::<u64>()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        if build_revision == 0 || build_revision > revision.get() {
            return Err(DurabilityError::InvalidStoredState.into());
        }
        DurableBuildState::stored_with_mana_policy(&row)?
    } else {
        DurableBuildState::default()
    };
    Ok(CharacterRestoreProgress {
        level,
        total_experience,
        build,
    })
}

fn check_offline_revision(
    expected: CharacterRevision,
    (revision, session_generation, busy): (String, Option<String>, bool),
) -> Result<Option<u64>, CharacterAuthorityError> {
    if busy {
        return Err(CharacterAuthorityError::Rejected);
    }
    let revision = revision
        .parse::<u64>()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    if revision != expected.get() {
        return Err(CharacterAuthorityError::Conflict);
    }
    let session_generation = session_generation
        .as_deref()
        .map(str::parse::<u64>)
        .transpose()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    if session_generation == Some(0) {
        return Err(DurabilityError::InvalidStoredState.into());
    }
    Ok(session_generation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adm_g18_character_restore_requires_offline_current_revision_and_valid_generation()
    -> Result<(), Box<dyn std::error::Error>> {
        let revision = CharacterRevision::new(12).map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            check_offline_revision(revision, ("12".into(), Some("9".into()), false)).ok(),
            Some(Some(9))
        );
        assert!(matches!(
            check_offline_revision(revision, ("12".into(), Some("9".into()), true)),
            Err(CharacterAuthorityError::Rejected)
        ));
        assert!(matches!(
            check_offline_revision(revision, ("11".into(), Some("9".into()), false)),
            Err(CharacterAuthorityError::Conflict)
        ));
        assert!(matches!(
            check_offline_revision(revision, ("12".into(), Some("0".into()), false)),
            Err(CharacterAuthorityError::Unavailable(
                DurabilityError::InvalidStoredState
            ))
        ));
        Ok(())
    }
}
