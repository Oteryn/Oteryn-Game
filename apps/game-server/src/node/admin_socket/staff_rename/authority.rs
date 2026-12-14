use super::{E, PgConnection, Reply, StaffRenameParams, StaffRenameTarget, read_error, refused};
use ed25519_dalek::VerifyingKey;
use oteryn_admin_contracts::{
    Operation, Request, RiskClass, staff_rename_reference, verify_signature,
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub(super) struct Window {
    issued_at: i64,
    expires_at: i64,
}

pub(super) fn request_window(
    request: &Request,
    params: &StaffRenameParams,
) -> Result<Window, Reply> {
    let op = Operation::CharacterRenameStaff;
    if request.actor.permission != op.permission()
        || !staff_rename_reference(&request.actor.admin_id)
    {
        return Err(refused(E::AdmForbidden));
    }
    if request.risk_class != RiskClass::R3 {
        return Err(refused(E::AdmRiskClassMismatch));
    }
    if !request.approvals.is_empty()
        || (request.dry_run && params.preview_digest.is_some())
        || [&request.request_id, &request.admin_operation_id]
            .into_iter()
            .any(|id| {
                !sqlx::types::Uuid::parse_str(id).is_ok_and(|uuid| {
                    uuid.get_version_num() == 7
                        && uuid.as_bytes()[8] & 0xc0 == 0x80
                        && uuid.to_string() == *id
                })
            })
    {
        return Err(refused(E::AdmInvalidParams));
    }
    if !request.reason.as_ref().is_some_and(|reason| {
        staff_rename_reference(&reason.code)
            && !reason.text.trim().is_empty()
            && reason.text.len() <= 1024
            && reason
                .ticket_ref
                .as_deref()
                .is_some_and(staff_rename_reference)
    }) {
        return Err(refused(E::AdmControlMissing));
    }
    let issued_at = timestamp(Some(&request.issued_at)).ok_or_else(|| refused(E::AdmExpired))?;
    let expires_at = timestamp(Some(&request.expires_at)).ok_or_else(|| refused(E::AdmExpired))?;
    if expires_at <= issued_at || expires_at - issued_at > 300 {
        return Err(refused(E::AdmExpired));
    }
    if timestamp(request.actor.step_up_at.as_deref())
        .is_none_or(|step| step > issued_at || issued_at - step > 300)
    {
        return Err(refused(E::AdmControlMissing));
    }
    Ok(Window {
        issued_at,
        expires_at,
    })
}

fn timestamp(value: Option<&str>) -> Option<i64> {
    OffsetDateTime::parse(value?, &Rfc3339)
        .ok()
        .map(OffsetDateTime::unix_timestamp)
}

pub(super) struct Grant {
    pub(super) revision: String,
    not_after: i64,
}

/// GPO-0 effect-authorization seam. On the ADM-01 base, the Game control
/// roster provides the current environment, signer, actor and World decision.
/// The row lock serializes a grant's revocation with the effect.
pub(super) async fn lock_effect_authorization(
    tx: &mut PgConnection,
    request: &Request,
    world: &str,
) -> Result<Grant, Reply> {
    let row: Option<(Vec<u8>, String, i64)> = sqlx::query_as(
        "SELECT public_key,authority_revision,floor(extract(epoch FROM not_after))::bigint
         FROM game_staff_rename_lock_grant($1,$2,$3::uuid)",
    )
    .bind(&request.signer_key_id)
    .bind(&request.actor.admin_id)
    .bind(world)
    .fetch_optional(tx)
    .await
    .map_err(read_error)?;
    let Some((public_key, revision, not_after)) = row else {
        return Err(refused(E::AdmForbidden));
    };
    let bytes = public_key.try_into().map_err(|_| Reply::ReadFailed)?;
    let key = VerifyingKey::from_bytes(&bytes).map_err(|_| Reply::ReadFailed)?;
    verify_signature(request, &request.signature, &key).map_err(|_| refused(E::AdmBadSignature))?;
    Ok(Grant {
        revision,
        not_after,
    })
}

impl Grant {
    pub(super) async fn check_window(
        &self,
        tx: &mut PgConnection,
        window: &Window,
    ) -> Result<(), Reply> {
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(tx)
                .await
                .map_err(read_error)?;
        if now >= self.not_after {
            return Err(refused(E::AdmForbidden));
        }
        if window.issued_at > now + 30 || now >= window.expires_at {
            return Err(refused(E::AdmExpired));
        }
        Ok(())
    }
}

pub(super) async fn lock_namelock(
    tx: &mut PgConnection,
    target: &StaffRenameTarget<'_>,
    params: &StaffRenameParams,
) -> Result<(), Reply> {
    if let Some(reference) = &params.namelock_ref {
        let revision = reference
            .decision_revision
            .parse::<i64>()
            .map_err(|_| refused(E::AdmInvalidParams))?;
        let current: bool = sqlx::query_scalar(
            "SELECT game_staff_rename_lock_namelock($1::uuid,$2,$3::uuid,$4::uuid)",
        )
        .bind(&reference.sanction_stream_id)
        .bind(revision)
        .bind(target.account)
        .bind(target.character)
        .fetch_one(tx)
        .await
        .map_err(read_error)?;
        if !current {
            return Err(refused(E::CharCmdStalePrecondition));
        }
    }
    Ok(())
}
