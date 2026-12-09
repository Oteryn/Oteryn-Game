//! Character-side transaction participants for ADM-G10. The caller owns the
//! transaction and retains the authorization and delivery fences through commit.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::db::try_lock_admission_relations;
use super::{DurabilityError, DurabilityRoot};
use crate::character_recovery_fence::{CharacterRecoveryFenceV1, SealedCharacterRecoveryFence};
use sqlx::{Postgres, Transaction, types::Uuid};

mod staff_grant;
pub mod stats;
pub use staff_grant::{GrantPreview, GrantRequest, PendingGrant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CharacterTarget {
    pub account: Uuid,
    pub character: Uuid,
    pub world: Uuid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    TargetNotFound,
    PreconditionFailed,
    PreviewStale,
    InvalidInput,
}

#[derive(Debug)]
pub enum Error {
    Refused(Refusal),
    ReadFailed(DurabilityError),
    WriteFailed(DurabilityError),
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Self::ReadFailed(error.into())
    }
}

/// The node captures this from its reconciled Character Authority. Both the
/// final domain read and the mutation use the same physical transaction.
pub struct CharacterAdminRecovery(CharacterRecoveryFenceV1);

impl CharacterAdminRecovery {
    /// An offline operation holds the original seal through its transaction.
    /// The target lock checks this captured record again before any mutation.
    pub fn for_offline_operation(seal: &SealedCharacterRecoveryFence<'_>) -> Self {
        Self(seal.record().clone())
    }

    pub fn capture(
        root: &DurabilityRoot,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> Result<Self, Error> {
        authority
            .record_for(root)
            .map(Self)
            .map_err(|_| Error::ReadFailed(DurabilityError::Unavailable))
    }

    pub async fn lock<'a, 'c>(
        &self,
        tx: &'a mut Transaction<'c, Postgres>,
        target: CharacterTarget,
    ) -> Result<LockedCharacter<'a, 'c>, Error> {
        assert_recovery_fence(tx, &self.0)
            .await
            .map_err(Error::ReadFailed)?;
        try_lock_admission_relations(tx)
            .await
            .map_err(Error::ReadFailed)?;
        sqlx::query("SELECT game_admin_lock_character_account($1,false)")
            .bind(target.account)
            .fetch_optional(&mut **tx)
            .await?;
        let root: Option<(i16, String)> = sqlx::query_as(
            "SELECT lifecycle, character_revision::text FROM game_admin_lock_character_root($1)
             WHERE account_id=$2 AND world_id=$3",
        )
        .bind(target.character)
        .bind(target.account)
        .bind(target.world)
        .fetch_optional(&mut **tx)
        .await?;
        let Some((1, revision)) = root else {
            return Err(Error::Refused(if root.is_none() {
                Refusal::TargetNotFound
            } else {
                Refusal::PreconditionFailed
            }));
        };

        // Resolve the canonical guard and the sole live session under the
        // admission relation fence. The lease and connection generations have
        // distinct meanings and stay distinct in preview evidence.
        let guard: Option<(String, String, Option<Uuid>)> = sqlx::query_as(
            "SELECT lease_generation::text, publication_revision::text, holder_game_session_id
             FROM game_durability_admission_character_guards
             WHERE character_id=$1 AND account_id=$2 AND world_id=$3 AND eligible",
        )
        .bind(target.character)
        .bind(target.account)
        .bind(target.world)
        .fetch_optional(&mut **tx)
        .await?;
        let Some((lease, admission_revision, holder)) = guard else {
            return Err(Error::Refused(Refusal::PreconditionFailed));
        };
        let session: Option<(Uuid, String, String, bool, Option<Uuid>)> = sqlx::query_as(
            "SELECT game_session_id, current_generation::text, character_lease_generation::text,
                    world_id=$3 AND runtime_scope_world_id=$3
                    AND runtime_scope_channel_id IS DISTINCT FROM $3, runtime_scope_channel_id
             FROM game_durability_reconnect_sessions
             WHERE account_id=$1 AND character_id=$2 AND session_state IN (1,2)",
        )
        .bind(target.account)
        .bind(target.character)
        .bind(target.world)
        .fetch_optional(&mut **tx)
        .await?;
        let owner: Option<Uuid> = sqlx::query_scalar(
            "SELECT holder_game_session_id FROM game_durability_admission_account_guards
             WHERE account_id=$1 AND presence_character_id=$2",
        )
        .bind(target.account)
        .bind(target.character)
        .fetch_optional(&mut **tx)
        .await?;
        if owner != holder
            || session.as_ref().map(|(id, _, _, _, _)| *id) != holder
            || session
                .as_ref()
                .is_some_and(|(_, _, generation, placement_matches, _)| {
                    generation != &lease || !placement_matches
                })
        {
            return Err(Error::Refused(Refusal::PreconditionFailed));
        }
        let closed: bool = sqlx::query_scalar("SELECT game_account_closure_closed($1)")
            .bind(target.account)
            .fetch_one(&mut **tx)
            .await?;
        if closed {
            return Err(Error::Refused(Refusal::PreconditionFailed));
        }

        Ok(LockedCharacter {
            tx,
            target,
            revision,
            admission_revision,
            lease,
            channel: session.as_ref().and_then(|row| row.4),
            session: session.map(|(id, generation, _, _, _)| (id, generation)),
        })
    }
}

pub struct LockedCharacter<'a, 'c> {
    tx: &'a mut Transaction<'c, Postgres>,
    target: CharacterTarget,
    revision: String,
    admission_revision: String,
    lease: String,
    session: Option<(Uuid, String)>,
    channel: Option<Uuid>,
}

impl LockedCharacter<'_, '_> {
    /// Use the already fenced transaction for shared ADM authority and preview
    /// evidence. The borrow cannot move the domain participant to another TX.
    pub fn connection(&mut self) -> &mut sqlx::PgConnection {
        self.tx
    }

    pub fn is_online(&self) -> bool {
        self.session.is_some()
    }

    pub fn character_revision(&self) -> &str {
        &self.revision
    }

    pub fn admission_revision(&self) -> &str {
        &self.admission_revision
    }

    pub fn lease_generation(&self) -> &str {
        &self.lease
    }

    pub fn current_channel(&self) -> Option<Uuid> {
        self.channel
    }

    pub fn current_session(&self) -> Option<(Uuid, &str)> {
        self.session
            .as_ref()
            .map(|(id, generation)| (*id, generation.as_str()))
    }
}

/// Base-only override, shared by the carrying-capacity and projection readers.
/// The caller already holds the root fence or a consistent read snapshot.
pub(in crate::durability) async fn read_capacity_override(
    tx: &mut Transaction<'_, Postgres>,
    character: Uuid,
) -> Result<Option<u32>, DurabilityError> {
    let value: Option<i64> = sqlx::query_scalar(
        "SELECT capacity_centi_ounces FROM game_adm_g10_capacity WHERE character_id=$1",
    )
    .bind(character)
    .fetch_optional(&mut **tx)
    .await?;
    value
        .map(u32::try_from)
        .transpose()
        .map_err(|_| DurabilityError::InvalidStoredState)
}
