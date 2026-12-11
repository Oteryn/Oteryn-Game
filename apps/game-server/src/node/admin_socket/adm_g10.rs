use super::{E, Preview, Reply, Scope, bind_effect_preview, read_error, refused};
use crate::character_recovery_fence::SealedCharacterRecoveryFence;
use crate::durability::admin_value::stats::{CorrectionRules, StatsPatch};
use crate::durability::admin_value::{
    CharacterAdminRecovery, CharacterTarget, Error, GrantRequest, LockedCharacter, Refusal,
};
use crate::durability::{DurabilityError, DurabilityRoot, SqlxFailureClass};
use oteryn_admin_contracts::adm_g10::{
    GmGrantImpact, GmGrantParams, GmGrantResult, GrantActivation, GrantedRole, NodeGmGrantResult,
    StatsSetParams, ValueChangeImpact,
};
use oteryn_admin_contracts::{
    Effect, NodeCommand, NodeResult, Operation, PreviewSession, Request, RiskClass,
};
use oteryn_gameplay_content::content::{
    blessing_catalogue::BlessingCatalogue, native_gameplay::NativeGameplayState,
};
use oteryn_gameplay_durability::admin_effects::{Attempt, AuthorityError, authorize_effect};
use serde::Deserialize;
use serde_json::Value;
use sqlx::{Postgres, Transaction, types::Uuid};

#[cfg(feature = "test-support")]
mod qualification;
mod stats;

#[cfg(feature = "test-support")]
pub use qualification::AdmG10Route;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Config {
    pub stats_set: bool,
    pub gm_grant: bool,
    pub maximum_gm_lifetime_seconds: u32,
}

pub(in crate::node) struct Owner<'a> {
    recovery: CharacterAdminRecovery,
    native: Option<&'a NativeGameplayState>,
    blessings: BlessingCatalogue,
    config: &'a Config,
}

impl<'a> Owner<'a> {
    pub(in crate::node) fn capture(
        root: &DurabilityRoot,
        authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
        native: Option<&'a NativeGameplayState>,
        config: &'a Config,
    ) -> Option<Self> {
        Self::with_recovery(
            CharacterAdminRecovery::capture(root, authority).ok()?,
            native,
            config,
        )
    }

    pub(super) fn capture_offline(
        seal: &SealedCharacterRecoveryFence<'_>,
        native: Option<&'a NativeGameplayState>,
        config: &'a Config,
    ) -> Option<Self> {
        Self::with_recovery(
            CharacterAdminRecovery::for_offline_operation(seal),
            native,
            config,
        )
    }

    fn with_recovery(
        recovery: CharacterAdminRecovery,
        native: Option<&'a NativeGameplayState>,
        config: &'a Config,
    ) -> Option<Self> {
        Some(Self {
            recovery,
            native,
            blessings: BlessingCatalogue::load().ok()?,
            config,
        })
    }
}

pub(super) fn handles(operation: Operation) -> bool {
    matches!(
        operation,
        Operation::PlayerGmGrant | Operation::PlayerStatsSet
    )
}

pub(super) fn validate(scope: &Scope<'_>, request: &Request, op: Operation) -> Result<(), E> {
    let owner = scope.value_changes.as_ref().ok_or(E::AdmUnknownOperation)?;
    if match op {
        Operation::PlayerGmGrant => {
            !owner.config.gm_grant || owner.config.maximum_gm_lifetime_seconds == 0
        }
        Operation::PlayerStatsSet => !owner.config.stats_set || owner.native.is_none(),
        _ => true,
    } {
        return Err(E::AdmUnknownOperation);
    }
    if request.risk_class < RiskClass::R3 {
        return Err(E::AdmRiskClassMismatch);
    }
    if request.actor.permission != op.permission() {
        return Err(E::AdmForbidden);
    }
    if request
        .reason
        .as_ref()
        .and_then(|r| r.ticket_ref.as_deref())
        .is_none_or(|reason| reason.is_empty() || reason.len() > 128)
        || request.dry_run && request.params.get("preview_digest").is_some()
    {
        return Err(E::AdmInvalidParams);
    }
    target(request)?;
    Ok(())
}

pub(super) async fn prepare(
    tx: &mut Transaction<'_, Postgres>,
    scope: &Scope<'_>,
    request: &Request,
    evidence: &Value,
    agent: &str,
    command: NodeCommand,
    attempt: Attempt,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    if attempt != Attempt::Registered {
        return Err(refused(E::AdmForbidden));
    }
    let owner = scope
        .value_changes
        .as_ref()
        .ok_or_else(|| refused(E::AdmUnknownOperation))?;
    let subject = target(request).map_err(refused)?;
    // The enclosing transaction fences admission and logout. Only resolve
    // the current session's Channel before checking the current Game grant.
    let channel: Option<Uuid> = sqlx::query_scalar::<_, Option<Uuid>>(
        "SELECT runtime_scope_channel_id FROM game_durability_reconnect_sessions
         WHERE account_id=$1 AND character_id=$2 AND world_id=$3 AND session_state IN (1,2)
         ORDER BY game_session_id LIMIT 1",
    )
    .bind(subject.account)
    .bind(subject.character)
    .bind(subject.world)
    .fetch_optional(&mut **tx)
    .await
    .map_err(read_error)?
    .flatten();
    let mut resolved_target =
        serde_json::to_value(&request.target).map_err(|_| refused(E::AdmInternal))?;
    if let Some(channel) = channel {
        resolved_target["channel_id"] = Value::String(channel.to_string());
    }
    authorize_effect(tx, evidence, &[resolved_target])
        .await
        .map_err(authority_error)?;
    let resolved = &mut owner
        .recovery
        .lock(tx, subject)
        .await
        .map_err(domain_error)?;
    let environment: String = sqlx::query_scalar("SELECT game_adm_g10_environment()")
        .fetch_one(resolved.connection())
        .await
        .map_err(read_error)?;
    let issuer = format!("platform/{environment}");
    let operation = canonical_uuid(Some(&request.admin_operation_id), true).map_err(refused)?;
    let reason = request
        .reason
        .as_ref()
        .and_then(|r| r.ticket_ref.as_deref())
        .ok_or_else(|| refused(E::AdmControlMissing))?;
    let actor = Actor {
        request,
        agent,
        environment: &environment,
        issuer: &issuer,
        operation,
        reason,
    };
    match command {
        NodeCommand::PlayerGmGrant(params) => grant(resolved, owner.config, actor, params).await,
        NodeCommand::PlayerStatsSet(params) => {
            stats::correct(resolved, owner, actor, *params).await
        }
        _ => Err(refused(E::AdmUnknownOperation)),
    }
}

/// Complete the restricted ANL event after the node receipt and the checked
/// authority decision exist in the same transaction as the native effect.
pub(super) async fn record_anl_event(
    tx: &mut Transaction<'_, Postgres>,
    request: &Request,
    receipt: &oteryn_admin_contracts::NodeReceipt,
) -> Result<(), Reply> {
    use crate::durability::{
        admin_action_audit::{
            AdminActionOutcome, AdminActionTargetV1, AdminActionV1, build_admin_action_envelope,
        },
        item_mint_audit::{TransactionEventRefV1, encode_bounded},
    };
    use time::{OffsetDateTime, format_description::well_known::Rfc3339};

    if request.dry_run || !handles(receipt.result.operation()) {
        return Ok(());
    }
    let (event_id, _) = oteryn_admin_contracts::adm_g10::result_metadata(&receipt.result)
        .ok_or_else(|| refused(E::AdmInternal))?;
    let event_id = canonical_uuid(Some(event_id), true).map_err(refused)?;
    let receipt_id = canonical_uuid(Some(&receipt.ledger_id), true).map_err(refused)?;
    let operation_id = canonical_uuid(Some(&receipt.operation_id), true).map_err(refused)?;
    let occurred_at = OffsetDateTime::parse(&receipt.completed_at, &Rfc3339)
        .map_err(|_| refused(E::AdmInternal))?;
    let occurred_at_ms = i64::try_from(occurred_at.unix_timestamp_nanos() / 1_000_000)
        .map_err(|_| refused(E::AdmInternal))?;
    let subject = target(request).map_err(refused)?;
    let action = AdminActionV1 {
        admin_operation_id: operation_id.as_bytes().to_vec(),
        operator_principal: request.actor.admin_id.clone(),
        target: Some(AdminActionTargetV1 {
            world_id: Some(subject.world.as_bytes().to_vec()),
            node_id: request
                .target
                .node_id
                .as_deref()
                .map(|node| canonical_uuid(Some(node), false).map(|id| id.as_bytes().to_vec()))
                .transpose()
                .map_err(refused)?,
            character_id: Some(subject.character.as_bytes().to_vec()),
            account_ref: Some(subject.account.as_bytes().to_vec()),
        }),
        receipt_id: receipt_id.as_bytes().to_vec(),
        outcome: AdminActionOutcome::Succeeded as i32,
        operation: request.operation.clone(),
    };
    let event = build_admin_action_envelope(
        *event_id.as_bytes(),
        occurred_at_ms,
        TransactionEventRefV1 {
            transaction_id: receipt_id.as_bytes().to_vec(),
            ordinal: 1,
            count: 1,
        },
        &action,
    )
    .map_err(|_| refused(E::AdmInternal))?;
    let wire = encode_bounded(&event, 1024).map_err(|_| refused(E::AdmInternal))?;
    let saved: bool = sqlx::query_scalar("SELECT game_adm_g10_record_anl_event($1,$2,$3,$4)")
        .bind(canonical_uuid(Some(&receipt.request_id), false).map_err(refused)?)
        .bind(event_id)
        .bind(receipt_id)
        .bind(wire)
        .fetch_one(&mut **tx)
        .await
        .map_err(super::write_error)?;
    if !saved {
        return Err(refused(E::AdmInternal));
    }
    Ok(())
}

struct Actor<'a> {
    request: &'a Request,
    agent: &'a str,
    environment: &'a str,
    issuer: &'a str,
    operation: Uuid,
    reason: &'a str,
}

async fn grant(
    character: &mut LockedCharacter<'_, '_>,
    config: &Config,
    actor: Actor<'_>,
    params: GmGrantParams,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    let expires_at: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM $1::text::timestamptz))::bigint")
            .bind(&params.grant_expires_at)
            .fetch_one(character.connection())
            .await
            .map_err(|error| {
                if error
                    .as_database_error()
                    .is_some_and(|db| db.code().is_some_and(|code| code.starts_with("22")))
                {
                    refused(E::AdmInvalidParams)
                } else {
                    read_error(error)
                }
            })?;
    let intent = GrantRequest {
        environment: actor.environment,
        principal: &params.principal,
        expected_roster_revision: &params.expected_roster_revision,
        expires_at,
        maximum_lifetime_seconds: config.maximum_gm_lifetime_seconds,
    };
    let plan = character
        .preview_grant(&intent)
        .await
        .map_err(domain_error)?;
    let revision = plan.grant_revision.to_string();
    let impact = ValueChangeImpact::PlayerGmGrant(Box::new(GmGrantImpact {
        environment: actor.environment.to_owned(),
        roster_revision: plan.roster_revision.clone(),
        enrollment_revision: plan.enrollment_revision.to_string(),
        key_fingerprint: plan.key_fingerprint.clone(),
        grant_revision: revision.clone(),
        character_revision: plan.character_revision.clone(),
        admission_revision: plan.admission_revision.clone(),
        lease_generation: plan.lease_generation.clone(),
        channel_id: character.current_channel().map(|id| id.to_string()),
        session: plan
            .session
            .as_ref()
            .map(|(id, generation)| PreviewSession {
                game_session_id: id.to_string(),
                generation: generation.clone(),
            }),
    }));
    let digest = bind_effect_preview(character.connection(), actor.request, impact).await?;
    let (audit_event_id, preview) = if actor.request.dry_run {
        let effect = Effect {
            aggregate: "staff_grant".into(),
            id: actor
                .request
                .target
                .character_id
                .clone()
                .ok_or_else(|| refused(E::AdmInvalidParams))?,
            before_revision: plan
                .grant_revision
                .checked_sub(1)
                .filter(|old| *old > 0)
                .map(|old| old.to_string()),
            after_revision: Some(revision.clone()),
        };
        (
            None,
            Some(Preview {
                effects: vec![effect],
                digest,
            }),
        )
    } else {
        let issued = character
            .stage_grant(
                &intent,
                Some(&plan),
                actor.issuer,
                actor.operation,
                actor.reason,
            )
            .await
            .map_err(domain_error)?;
        (Some(issued.event_id.to_string()), None)
    };
    Ok((
        NodeResult::PlayerGmGrant(NodeGmGrantResult {
            value: GmGrantResult {
                principal: params.principal,
                role: GrantedRole::GM,
                grant_expires_at: params.grant_expires_at,
                activation: GrantActivation::PendingRosterReload,
            },
            audit_event_id,
            effective_revision: revision,
        }),
        preview,
    ))
}

fn target(request: &Request) -> Result<CharacterTarget, E> {
    Ok(CharacterTarget {
        account: canonical_uuid(request.target.account_ref.as_deref(), false)?,
        character: canonical_uuid(request.target.character_id.as_deref(), true)?,
        world: canonical_uuid(request.target.world_id.as_deref(), true)?,
    })
}

fn canonical_uuid(value: Option<&str>, require_v7: bool) -> Result<Uuid, E> {
    let value = value.ok_or(E::AdmInvalidParams)?;
    let id = Uuid::parse_str(value).map_err(|_| E::AdmInvalidParams)?;
    if id.is_nil()
        || id.to_string() != value
        || (require_v7 && (id.get_version_num() != 7 || id.as_bytes()[8] & 0xc0 != 0x80))
    {
        return Err(E::AdmInvalidParams);
    }
    Ok(id)
}

fn authority_error(error: AuthorityError) -> Reply {
    match error {
        AuthorityError::Forbidden => refused(E::AdmForbidden),
        AuthorityError::Expired => refused(E::AdmExpired),
        AuthorityError::Database(error) => read_error(error),
    }
}

fn domain_error(error: Error) -> Reply {
    match error {
        Error::Refused(Refusal::TargetNotFound) => refused(E::AdmTargetNotFound),
        Error::Refused(Refusal::PreconditionFailed) => refused(E::AdmPreconditionFailed),
        Error::Refused(Refusal::PreviewStale) => refused(E::AdmPreviewStale),
        Error::Refused(Refusal::InvalidInput) => refused(E::AdmInvalidParams),
        Error::ReadFailed(DurabilityError::Database(SqlxFailureClass::RetryableStatement))
        | Error::WriteFailed(DurabilityError::Database(SqlxFailureClass::RetryableStatement)) => {
            refused(E::AdmBusy)
        }
        Error::ReadFailed(_) => Reply::ReadFailed,
        Error::WriteFailed(_) => refused(E::AdmInternal),
    }
}
