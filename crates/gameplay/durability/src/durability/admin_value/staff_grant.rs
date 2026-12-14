//! A grant decision makes one exact enrollment eligible for a later verified
//! native roster load. Neither planning nor staging edits the staff roster.
use super::{Error, LockedCharacter, Refusal};
use sqlx::types::Uuid;

pub struct GrantRequest<'a> {
    pub environment: &'a str,
    pub principal: &'a str,
    pub expected_roster_revision: &'a str,
    pub expires_at: i64,
    pub maximum_lifetime_seconds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantPreview {
    pub roster_revision: String,
    pub enrollment_revision: i64,
    pub key_fingerprint: String,
    pub grant_revision: i64,
    pub character_revision: String,
    pub admission_revision: String,
    pub lease_generation: String,
    pub session: Option<(Uuid, String)>,
}

/// Returned while the domain effect and its outbox are still uncommitted.
pub struct PendingGrant {
    pub event_id: Uuid,
    pub revision: i64,
}

impl LockedCharacter<'_, '_> {
    pub async fn preview_grant(
        &mut self,
        request: &GrantRequest<'_>,
    ) -> Result<GrantPreview, Error> {
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&mut **self.tx)
                .await?;
        if request.expires_at <= now
            || request.expires_at > now.saturating_add(i64::from(request.maximum_lifetime_seconds))
        {
            return Err(Error::Refused(Refusal::InvalidInput));
        }
        let roster: Option<(String, String)> = sqlx::query_as(
            "SELECT h.activation_sha256, l.roster_sha256 FROM game_staff_control_heads h
             JOIN game_staff_control_links l ON l.environment=h.environment AND l.control_seq=h.control_seq
             WHERE h.environment=$1 AND l.activation_sha256=h.activation_sha256 FOR SHARE OF h",
        )
        .bind(request.environment)
        .fetch_optional(&mut **self.tx)
        .await?;
        let Some((activation, roster_revision)) = roster else {
            return Err(Error::Refused(Refusal::PreconditionFailed));
        };
        if roster_revision != request.expected_roster_revision {
            return Err(Error::Refused(Refusal::PreviewStale));
        }
        let enrollment: Option<(String, i64)> = sqlx::query_as(
            "SELECT key_fingerprint, revision FROM game_adm_g10_staff_enrollment
             WHERE environment=$1 AND principal=$2 AND account_id=$3 AND character_id=$4
               AND world_id=$5 AND enabled",
        )
        .bind(request.environment)
        .bind(request.principal)
        .bind(self.target.account)
        .bind(self.target.character)
        .bind(self.target.world)
        .fetch_optional(&mut **self.tx)
        .await?;
        let Some((key_fingerprint, enrollment_revision)) = enrollment else {
            return Err(Error::Refused(Refusal::PreconditionFailed));
        };

        let blocked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_staff_rosters
                           WHERE environment=$1 AND activation_sha256=$2 AND principal=$3)
                 OR EXISTS(SELECT 1 FROM game_staff_character_groups
                           WHERE environment=$1 AND activation_sha256=$2 AND character_id=$4)
                 OR EXISTS(SELECT 1 FROM game_adm_g10_pending_gm_grants
                           WHERE environment=$1 AND character_id=$4 AND expires_at>$5)
                 OR EXISTS(SELECT 1 FROM game_adm_g10_pending_gm_grants
                           WHERE environment=$1 AND principal=$3 AND expires_at>$5)",
        )
        .bind(request.environment)
        .bind(&activation)
        .bind(request.principal)
        .bind(self.target.character)
        .bind(now)
        .fetch_one(&mut **self.tx)
        .await?;
        if blocked {
            return Err(Error::Refused(Refusal::PreconditionFailed));
        }

        let prior: Option<i64> = sqlx::query_scalar(
            "SELECT grant_revision FROM game_adm_g10_pending_gm_grants
             WHERE environment=$1 AND principal=$2 ORDER BY grant_revision DESC LIMIT 1",
        )
        .bind(request.environment)
        .bind(request.principal)
        .fetch_optional(&mut **self.tx)
        .await?;
        let revision = prior
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(Error::Refused(Refusal::PreconditionFailed))?;
        Ok(GrantPreview {
            roster_revision,
            enrollment_revision,
            key_fingerprint,
            grant_revision: revision,
            character_revision: self.revision.clone(),
            admission_revision: self.admission_revision.clone(),
            lease_generation: self.lease.clone(),
            session: self.session.clone(),
        })
    }

    /// Recompute the native facts under the commit locks. This participant
    /// does not commit. The ADM handler must still record the shared receipt
    /// and complete the delivery attempt in this transaction.
    pub async fn stage_grant(
        &mut self,
        request: &GrantRequest<'_>,
        preview: Option<&GrantPreview>,
        issuer: &str,
        operation: Uuid,
        reason_ref: &str,
    ) -> Result<PendingGrant, Error> {
        let current = self.preview_grant(request).await?;
        if preview.is_some_and(|before| before != &current) {
            return Err(Error::Refused(Refusal::PreviewStale));
        }
        let event_id: Option<Uuid> = sqlx::query_scalar(
            "WITH decision AS (SELECT floor(extract(epoch FROM clock_timestamp()))::bigint AS now),
             effect AS (
                 INSERT INTO game_adm_g10_pending_gm_grants
                    (environment, issuer, operation_id, principal, account_id, character_id, world_id,
                     key_fingerprint, enrollment_revision, expected_roster_revision, grant_revision,
                     granted_at, expires_at)
                 SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,now,$12
                 FROM decision WHERE now < $12
                 RETURNING granted_at
             )
             INSERT INTO game_adm_g10_admin_outbox
                (environment,issuer,operation_id,operation,reason_ref,occurred_at)
             SELECT $1,$2,$3,'player.gm.grant',$13,granted_at FROM effect RETURNING event_id",
        )
        .bind(request.environment)
        .bind(issuer)
        .bind(operation)
        .bind(request.principal)
        .bind(self.target.account)
        .bind(self.target.character)
        .bind(self.target.world)
        .bind(&current.key_fingerprint)
        .bind(current.enrollment_revision)
        .bind(&current.roster_revision)
        .bind(current.grant_revision)
        .bind(request.expires_at)
        .bind(reason_ref)
        .fetch_optional(&mut **self.tx)
        .await
        .map_err(|error| Error::WriteFailed(error.into()))?;
        Ok(PendingGrant {
            event_id: event_id.ok_or(Error::Refused(Refusal::InvalidInput))?,
            revision: current.grant_revision,
        })
    }
}
