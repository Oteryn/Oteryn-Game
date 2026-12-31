//! ADM registration and transaction boundary for the staff rename profile.
mod authority;

use super::{
    E, NodeAdminRequest, NodeReceipt, NodeResult, PgConnection, Prepared, Preview, Reply, Scope,
    Validated, append_ledger, check_custody, digest, read_error, refused, write_error,
};
pub(in crate::node) use crate::durability::character_services::staff_rename::StaffRenameRecovery;
use crate::durability::{
    DurabilityError, DurabilityRoot, SqlxFailureClass,
    character_authority::ReconciledCharacterAuthority,
    character_services::staff_rename::{StaffRenameRefusal, StaffRenameTarget, plan_staff_rename},
    runtime_scope_assignment::NodeIncarnationProof,
};
use oteryn_admin_contracts::{Effect, StaffRenameParams, StaffRenameResult};
use sqlx::Acquire;

/// Execute through the same GameNode route as the private socket.
pub struct StaffRenameRoute(Scope<'static>);

impl StaffRenameRoute {
    pub fn new(
        root: &DurabilityRoot,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        world: crate::foundation::WorldId,
        channel: crate::foundation::ChannelId,
        generation: u64,
    ) -> Self {
        Self(Scope {
            spawn: None,
            raid: None,
            world: super::uuid_text(world.as_bytes()),
            channel: super::uuid_text(channel.as_bytes()),
            registration: node.fact(),
            generation,
            staff_rename_recovery: StaffRenameRecovery::capture(root, authority),
            value_changes: None,
            messages: None,
            saves: None,
        })
    }

    pub(in crate::node) fn into_scope<'a>(
        self,
        value_changes: Option<super::adm_g10::Owner<'a>>,
        raid: Option<super::raid::Context<'a, 'a, 'a>>,
        spawn: Option<super::spawn::Context<'a>>,
        messages: Option<super::messages::Context<'a>>,
        saves: Vec<crate::gameplay_transport::gameplay_drain::ChannelSaves>,
    ) -> Scope<'a> {
        Scope {
            spawn,
            raid,
            value_changes,
            messages,
            saves: Some(saves),
            ..self.0
        }
    }

    pub async fn execute(&self, root: &DurabilityRoot, request: NodeAdminRequest) -> Reply {
        if request.request.operation
            != oteryn_admin_contracts::Operation::CharacterRenameStaff.name()
        {
            return refused(E::AdmUnknownOperation);
        }
        super::execute(root, &self.0, request).await
    }
}

pub(super) async fn prepare<'a>(
    holder: &'a mut PgConnection,
    scope: &Scope<'_>,
    input: &Validated,
    params: &StaffRenameParams,
    deadline: tokio::time::Instant,
) -> Result<Prepared<'a>, Reply> {
    let request = &input.envelope.request;
    let window = authority::request_window(request, params)?;
    let target = StaffRenameTarget {
        account: request
            .target
            .account_ref
            .as_deref()
            .ok_or_else(|| refused(E::AdmInvalidParams))?,
        character: request
            .target
            .character_id
            .as_deref()
            .ok_or_else(|| refused(E::AdmInvalidParams))?,
        world: &scope.world,
    };

    let mut tx = crate::durability::begin_semantic_transaction(holder, deadline)
        .await
        .map_err(super::admin_begin_reply)?;
    sqlx::query("SET LOCAL lock_timeout = '100ms'")
        .execute(&mut *tx)
        .await
        .map_err(read_error)?;
    let grant = authority::lock_effect_authorization(&mut tx, request, &scope.world).await?;

    // The one Platform staff issuer owns a global ADM operation ID namespace.
    // Reserve that key before inspecting or inserting the durable receipt.
    let locked: bool = sqlx::query_scalar(
        "SELECT pg_try_advisory_xact_lock(hashtextextended('admin-staff-rename:' || $1, 0))",
    )
    .bind(&request.admin_operation_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(read_error)?;
    if !locked {
        return Err(refused(E::AdmBusy));
    }
    let retained: Vec<(String, sqlx::types::Json<NodeReceipt>)> = sqlx::query_as(
        "SELECT binding,receipt FROM admin_node_receipts
         WHERE operation_id=$1::uuid OR request_id=$2::uuid LIMIT 2",
    )
    .bind(&request.admin_operation_id)
    .bind(&request.request_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(read_error)?;
    if let [(binding, receipt)] = retained.as_slice()
        && binding == &input.binding
        && receipt.operation_id == request.admin_operation_id
        && matches!(receipt.result, NodeResult::CharacterRenameStaff(_))
    {
        return Ok(Prepared::Replied(Reply::Completed {
            receipt: Box::new(receipt.0.clone()),
        }));
    }
    let claimed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM admin_command_claims
                       WHERE operation_id=$1::uuid OR request_id=$2::uuid)",
    )
    .bind(&request.admin_operation_id)
    .bind(&request.request_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(read_error)?;
    if !retained.is_empty() || claimed {
        return Err(refused(E::AdmIdempotencyConflict));
    }

    grant.check_window(&mut tx, &window).await?;
    if !request.dry_run && params.preview_digest.is_none() {
        return Err(refused(E::AdmPreviewStale));
    }
    scope
        .staff_rename_recovery
        .as_ref()
        .ok_or_else(|| refused(E::AdmTargetUnavailable))?
        .lock_offline_fences(&mut tx)
        .await
        .map_err(owner_error)?;
    check_custody(&mut tx, scope).await?;
    authority::lock_namelock(&mut tx, &target, params).await?;

    // Name probing can release an expired hold. Roll back that probe in a dry
    // run before writing the ADM preview receipt. Execution retains the lock.
    let mut probe = tx.begin().await.map_err(read_error)?;
    let plan = plan_staff_rename(
        &mut probe,
        target,
        &params.expected_character_revision,
        &params.requested_name,
    )
    .await
    .map_err(owner_error)?
    .map_err(|refusal| rename_refusal(refusal, request.dry_run))?;
    let effects = vec![Effect {
        aggregate: "character".into(),
        id: request
            .target
            .character_id
            .clone()
            .ok_or_else(|| refused(E::AdmInvalidParams))?,
        before_revision: Some(plan.revision.to_string()),
        after_revision: Some(plan.next_revision.to_string()),
    }];
    let intent = params
        .effect_intent(request)
        .map_err(|_| refused(E::AdmInvalidParams))?;
    let preview_digest = digest(&(
        "character.rename.staff/v1/preview",
        intent,
        &grant.revision,
        &plan.previous_name,
        &effects,
    ))
    .map_err(|_| refused(E::AdmInternal))?;
    let (projection, preview) = if request.dry_run {
        let projection = plan
            .current_projection(&mut probe)
            .await
            .map_err(owner_error)?;
        probe.rollback().await.map_err(read_error)?;
        (
            projection,
            Some(Preview {
                effects,
                digest: preview_digest,
            }),
        )
    } else {
        if params.preview_digest.as_deref() != Some(&preview_digest)
            || !preview_issued(&mut probe, &preview_digest).await?
        {
            return Err(refused(E::AdmPreviewStale));
        }
        // Release the savepoint before inserting history. Its proof requires
        // the history, receipt and ledger tuple to have the same transaction ID.
        probe.commit().await.map_err(write_error)?;
        let projection = plan
            .apply(&mut tx, &request.admin_operation_id, &grant.revision)
            .await
            .map_err(|error| match error {
                DurabilityError::Database(SqlxFailureClass::RetryableStatement) => {
                    refused(E::AdmBusy)
                }
                _ => refused(E::AdmTargetUnavailable),
            })?;
        (projection, None)
    };
    let result = NodeResult::CharacterRenameStaff(StaffRenameResult {
        previous_name: plan.previous_name,
        name: plan.name.into(),
        character_revision: plan.next_revision.to_string(),
        projection_epoch: projection.epoch,
        projection_revision: projection.revision,
    });
    let (ledger_id, completed_at) = append_ledger(&mut tx, &input.envelope, &result).await?;
    let receipt = Box::new(NodeReceipt {
        ledger_id,
        request_id: request.request_id.clone(),
        operation_id: request.admin_operation_id.clone(),
        completed_at,
        preview,
        preview_revision: None,
        result,
    });
    sqlx::query(
        "INSERT INTO admin_node_receipts(operation_id,request_id,binding,receipt)
         VALUES($1::uuid,$2::uuid,$3,$4)",
    )
    .bind(&receipt.operation_id)
    .bind(&receipt.request_id)
    .bind(&input.binding)
    .bind(sqlx::types::Json(receipt.as_ref()))
    .execute(&mut *tx)
    .await
    .map_err(write_error)?;
    sqlx::query("SET CONSTRAINTS game_character_staff_rename_change_proven IMMEDIATE")
        .execute(&mut *tx)
        .await
        .map_err(write_error)?;

    grant.check_window(&mut tx, &window).await?;
    Ok(Prepared::Commit(tx, receipt))
}

async fn preview_issued(tx: &mut PgConnection, digest: &str) -> Result<bool, Reply> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM admin_node_receipts
         WHERE receipt #>> '{result,operation}'='character.rename.staff'
           AND receipt->'preview' <> 'null'::jsonb AND receipt #>> '{preview,digest}'=$1)",
    )
    .bind(digest)
    .fetch_one(tx)
    .await
    .map_err(read_error)
}

fn owner_error(error: DurabilityError) -> Reply {
    match error {
        DurabilityError::Database(SqlxFailureClass::RetryableStatement) => refused(E::AdmBusy),
        DurabilityError::Unavailable => refused(E::AdmTargetUnavailable),
        _ => Reply::ReadFailed,
    }
}

fn rename_refusal(refusal: StaffRenameRefusal, dry_run: bool) -> Reply {
    refused(match refusal {
        StaffRenameRefusal::NameInvalid => E::CharCmdNameInvalid,
        StaffRenameRefusal::NameUnavailable => E::CharCmdNameUnavailable,
        StaffRenameRefusal::OwnerMismatch => E::CharCmdOwnerMismatch,
        StaffRenameRefusal::CharacterInSession => E::CharCmdCharacterInSession,
        StaffRenameRefusal::StalePrecondition if !dry_run => E::AdmPreviewStale,
        StaffRenameRefusal::StalePrecondition => E::CharCmdStalePrecondition,
    })
}
