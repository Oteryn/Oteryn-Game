//! R4 placement in the offline admin transaction.
use super::{Scope, bind_effect_preview, check_custody, check_expiry, read_error, refused};
use oteryn_admin_contracts::{
    Effect, ErrorCode as E, NodeAdminReply as Reply, NodeResult, Operation, PlacementParams,
    Preview, Request, RiskClass,
};
use oteryn_gameplay_durability::{
    admin_effects::{AuthorityError, authorize_effect},
    durability::{DurabilityRoot, character_services::placement_lock_busy},
};
use serde_json::{Value, json};
use sqlx::PgTransaction;

const AUTHENTICATION_FRESH_MS: u64 = 5 * 60 * 1000;
const CONSENT_WINDOW_MS: u64 = 30 * 60 * 1000;

pub(super) fn validate(request: &Request, params: &PlacementParams) -> Result<(), E> {
    if !params.matches_request(request) {
        return Err(E::AdmInvalidParams);
    }
    if request.risk_class != RiskClass::R4 {
        return Err(E::AdmRiskClassMismatch);
    }
    if request.actor.permission != Operation::CharacterTransferPlacement.permission() {
        return Err(E::AdmForbidden);
    }
    if !request.reason.as_ref().is_some_and(|reason| {
        !reason.code.trim().is_empty()
            && !reason.text.trim().is_empty()
            && reason
                .ticket_ref
                .as_ref()
                .is_some_and(|ticket| !ticket.trim().is_empty())
    }) {
        return Err(E::AdmControlMissing);
    }
    let owner = params.account_id.as_str();
    if request.actor.admin_id == owner
        || request
            .approvals
            .iter()
            .any(|approval| approval.admin_id == owner)
    {
        return Err(E::AdmForbidden);
    }
    Ok(())
}

async fn several_channels(tx: &mut PgTransaction<'_>, world: &str) -> Result<bool, Reply> {
    sqlx::query_scalar(
        "SELECT count(*) > 1 FROM game_runtime_scope_assignments
         WHERE scope_kind=1 AND state=1 AND world_id=$1::text::uuid",
    )
    .bind(world)
    .fetch_one(&mut **tx)
    .await
    .map_err(read_error)
}

pub(super) async fn execute(
    root: &DurabilityRoot,
    tx: &mut PgTransaction<'_>,
    scope: &Scope<'_>,
    request: &Request,
    request_json: &Value,
    agent: &str,
    params: PlacementParams,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    root.lock_admin_placement(tx, &params)
        .await
        .map_err(|error| {
            if placement_lock_busy(&error) {
                refused(E::AdmBusy)
            } else {
                Reply::ReadFailed
            }
        })?;
    check_custody(tx, scope).await?;
    check_expiry(tx, &request.expires_at).await?;
    check_staff_step_up(tx, request).await?;
    check_owner_consent(tx, request, &params).await?;
    // The database would take the lowest ready Channel for a destination that names none.
    let (destination, named) = params.placement.destination();
    if named.is_none() && several_channels(tx, destination).await? {
        return Err(refused(E::AdmTargetUnavailable));
    }

    let targets =
        [params.placement.source(), params.placement.destination()].map(|(world, channel)| {
            let mut target = request_json["target"].clone();
            target["placement_world_id"] = json!(world);
            target["placement_channel_id"] = json!(channel);
            target["placement_profile"] = json!(params.authorization.profile());
            target
        });
    authorize_effect(tx, request_json, &targets)
        .await
        .map_err(|error| match error {
            AuthorityError::Forbidden => refused(E::AdmForbidden),
            AuthorityError::Expired => refused(E::AdmExpired),
            AuthorityError::Database(error) => read_error(error),
        })?;
    // Keep any pending Store hold locked from eligibility through receipt commit.
    if params.placement.destination().1.is_none() {
        sqlx::query("SELECT game_admin_lock_world_placement_store_hold($1::uuid)")
            .bind(params.character_id.as_str())
            .execute(&mut **tx)
            .await
            .map_err(read_error)?;
    }
    let prepared = root
        .prepare_admin_placement(tx, request, &params)
        .await
        .map_err(|error| {
            if placement_lock_busy(&error) {
                refused(E::AdmBusy)
            } else {
                Reply::ReadFailed
            }
        })?
        .map_err(refused)?;
    let digest = bind_effect_preview(tx, request, prepared.impact(scope.generation)).await?;
    if request.dry_run {
        let result = prepared.result().clone();
        let preview = Preview {
            effects: vec![Effect {
                aggregate: "character_placement".into(),
                id: result.character_id.clone(),
                before_revision: Some(params.expected_character_revision.as_str().into()),
                after_revision: Some(result.character_revision.clone()),
            }],
            digest,
        };
        return Ok((
            NodeResult::CharacterTransferPlacement(result),
            Some(preview),
        ));
    }
    // No mutation has escaped this transaction. A failed write can be
    // conclusively rolled back here, whereas a lost commit reply is unknown.
    let result = root
        .commit_admin_placement(tx, request, agent, prepared)
        .await
        .map_err(|error| {
            if placement_lock_busy(&error) {
                refused(E::AdmBusy)
            } else {
                refused(E::AdmTargetUnavailable)
            }
        })?;
    Ok((NodeResult::CharacterTransferPlacement(result), None))
}

async fn check_owner_consent(
    tx: &mut PgTransaction<'_>,
    request: &Request,
    params: &PlacementParams,
) -> Result<(), Reply> {
    let Some((authenticated, consented, expires)) = params.authorization.owner_window() else {
        return Ok(());
    };
    if consented
        .checked_sub(authenticated)
        .is_none_or(|elapsed| elapsed >= AUTHENTICATION_FRESH_MS)
        || expires
            .checked_sub(consented)
            .is_none_or(|elapsed| elapsed == 0 || elapsed > CONSENT_WINDOW_MS)
    {
        return Err(refused(E::AdmForbidden));
    }
    // The common deferred deadline keeps the whole transaction inside the
    // signed window, which in turn must be contained in the consent window.
    let within: bool = sqlx::query_scalar(
        "SELECT $1::bigint <= floor(extract(epoch FROM $2::text::timestamptz)*1000)
            AND extract(epoch FROM $3::text::timestamptz)*1000 <= $4::bigint",
    )
    .bind(consented as i64)
    .bind(&request.issued_at)
    .bind(&request.expires_at)
    .bind(expires as i64)
    .fetch_one(&mut **tx)
    .await
    .map_err(read_error)?;
    if !within {
        return Err(refused(E::AdmExpired));
    }
    Ok(())
}

async fn check_staff_step_up(tx: &mut PgTransaction<'_>, request: &Request) -> Result<(), Reply> {
    if request.approvals.len() != usize::from(!request.dry_run) {
        return Err(refused(E::AdmControlMissing));
    }
    let valid: bool = sqlx::query_scalar(
        "SELECT coalesce($1::text::timestamptz <= $2::text::timestamptz
                 AND clock_timestamp() < $1::text::timestamptz + interval '5 minutes',false)",
    )
    .bind(request.actor.step_up_at.as_deref())
    .bind(&request.issued_at)
    .fetch_one(&mut **tx)
    .await
    .map_err(read_error)?;
    if !valid {
        return Err(refused(E::AdmControlMissing));
    }
    Ok(())
}
