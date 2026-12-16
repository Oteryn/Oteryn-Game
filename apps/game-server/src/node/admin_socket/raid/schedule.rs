//! Admission and native scheduler consumption of an independently authorized
//! one-stage raid reservation.
use super::ProductionKey;
use super::{
    Context, auth_error, authority_targets, channel_revisions, expected_state, plan_error,
    read_error, record_preview, refused, store_error, validate_request,
};
use crate::durability::raid_schedule::{
    OperatorRaidTrigger, OperatorRaidTriggerError, PreparedOperatorRaid,
};
use crate::durability::{CheckoutOutcome, DurabilityError};
use crate::node::{
    admin_socket::{Scope, write_error},
    uuid_bytes, uuid_text,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use oteryn_admin_contracts::{
    EffectPreview, EffectPreviewImpact, ErrorCode as E, NodeAdminReply as Reply, NodeAdminRequest,
    NodeResult, Operation, Preview,
    adm_g13::{
        RaidScheduleParams, RaidScheduleResult,
        schedule::{OPERATION, Revisions, job, schedule_id},
    },
    digest,
};
use oteryn_gameplay_durability::admin_effects::{
    Attempt, EffectStageDecision, EffectStageExecution, admit_effect_job,
    authority_deadline_elapsed, authorize_effect, begin_effect_stage, commit_effect_stage,
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{Acquire, PgConnection, PgTransaction};

const HORIZON_MS: i64 = 15 * 60_000;

#[derive(Serialize)]
struct ScheduleImpact<'a> {
    kind: &'static str,
    raid_key: &'a str,
    bundle_digest: &'a str,
    raid_state_digest: &'a str,
    channels: &'a [super::ChannelRevision],
    scheduled_at_ms: u64,
    start_before_ms: u64,
}

impl EffectPreviewImpact for ScheduleImpact<'_> {
    fn operation(&self) -> &'static str {
        Operation::WorldRaidSchedule.name()
    }
}

pub(in crate::node::admin_socket) async fn admit(
    tx: &mut PgTransaction<'_>,
    scope: &Scope<'_>,
    envelope: &NodeAdminRequest,
    request_json: &Value,
    params: RaidScheduleParams,
    attempt: Attempt,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    let context = scope
        .raid
        .as_ref()
        .filter(|context| context.schedule_enabled)
        .ok_or_else(|| refused(E::AdmForbidden))?;
    let raid_key = params.raid_key.as_str();
    validate_request(
        context,
        &envelope.request,
        raid_key,
        attempt,
        Operation::WorldRaidSchedule,
    )?;
    let key = ProductionKey::new(raid_key).map_err(|_| refused(E::AdmInvalidParams))?;
    let start = i64::try_from(params.scheduled_at_ms).map_err(|_| refused(E::AdmInvalidParams))?;
    let deadline =
        i64::try_from(params.start_before_ms).map_err(|_| refused(E::AdmInvalidParams))?;
    let bundle = URL_SAFE_NO_PAD.encode(context.bundle_digest);
    if bundle != params.expected_bundle_digest.as_str() {
        return Err(refused(E::AdmPreviewStale));
    }
    let mut plan = context
        .root
        .prepare_operator_raid_trigger(
            tx,
            context.character,
            context.node,
            &context.catalogue,
            proposal(context, &key, params.stage_id.as_str())?,
        )
        .await
        .map_err(plan_error)?;
    let (now, encoded_deadline): (i64, String) = sqlx::query_as(
        "SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint,
                to_char(to_timestamp($1::bigint / 1000.0) AT TIME ZONE 'UTC',
                        'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"')",
    )
    .bind(deadline)
    .fetch_one(plan.connection())
    .await
    .map_err(read_error)?;
    if start <= now || deadline > now.saturating_add(HORIZON_MS) {
        return Err(refused(E::AdmPreconditionFailed));
    }
    if encoded_deadline != params.plan_expires_at {
        return Err(refused(E::AdmInvalidParams));
    }
    let channels = channel_revisions(plan.targets());
    let revisions = revision_cut(&plan, raid_key, bundle, &channels)?;
    if revisions.raid_state_digest != params.expected_raid_state_digest.as_str()
        || revisions.channel_set_digest != params.expected_channel_set_digest.as_str()
    {
        return Err(refused(E::AdmPreviewStale));
    }
    let targets = authority_targets(&scope.world, &channels);
    let job = job(&params, targets.clone(), &revisions).map_err(internal)?;
    let plan_digest = job.digest().map_err(internal)?;
    let job_id = job.job_id.clone();
    if plan_digest != params.plan_digest.as_str() {
        return Err(refused(E::AdmPreviewStale));
    }
    let request = &envelope.request;
    let artifact = EffectPreview::new(
        request,
        ScheduleImpact {
            kind: "raid_schedule",
            raid_key,
            bundle_digest: &revisions.bundle_digest,
            raid_state_digest: &revisions.raid_state_digest,
            channels: &channels,
            scheduled_at_ms: params.scheduled_at_ms,
            start_before_ms: params.start_before_ms,
        },
    )
    .map_err(internal)?;
    if !request.dry_run {
        artifact.require_match(request).map_err(refused)?;
    }
    authorize_effect(plan.connection(), request_json, &targets)
        .await
        .map_err(auth_error)?;
    let preview = if request.dry_run {
        Some(
            record_preview(
                plan.connection(),
                request_json,
                &artifact,
                raid_key,
                &revisions.bundle_digest,
                &revisions.raid_state_digest,
                &channels,
            )
            .await?,
        )
    } else {
        let ready = admit_effect_job(
            plan.connection(),
            request_json,
            &envelope.agent_id,
            &serde_json::to_value(job).map_err(internal)?,
            &plan_digest,
        )
        .await
        .map_err(write_error)?;
        if !ready {
            return Err(refused(E::AdmForbidden));
        }
        sqlx::query(
            "INSERT INTO game_raid_operator_reservations
             (schedule_id, stage_id, world_id, raid_key, reset_epoch, not_before_ms,
              deadline_ms, selected_revisions)
             VALUES ($1::text::uuid,$2::text::uuid,$3::text::uuid,$4,$5::text::numeric,$6,$7,$8)",
        )
        .bind(&job_id)
        .bind(params.stage_id.as_str())
        .bind(&scope.world)
        .bind(raid_key)
        .bind(context.reset_epoch.to_string())
        .bind(start)
        .bind(deadline)
        .bind(sqlx::types::Json(&revisions))
        .execute(plan.connection())
        .await
        .map_err(write_error)?;
        None
    };
    Ok((
        NodeResult::WorldRaidSchedule(RaidScheduleResult {
            schedule_id: schedule_id(&params.stage_id).map_err(internal)?,
        }),
        preview,
    ))
}

fn revision_cut(
    plan: &PreparedOperatorRaid<'_, '_>,
    raid_key: &str,
    bundle_digest: String,
    channels: &[super::ChannelRevision],
) -> Result<Revisions, Reply> {
    Ok(Revisions {
        bundle_digest,
        raid_state_digest: expected_state(plan.before(), raid_key)?,
        channel_set_digest: digest(&channels).map_err(internal)?,
    })
}

fn proposal<'a>(
    context: &Context<'_, '_, '_>,
    key: &'a ProductionKey,
    stage_id: &str,
) -> Result<OperatorRaidTrigger<'a>, Reply> {
    let firing_id = uuid_bytes(stage_id).ok_or_else(|| refused(E::AdmInternal))?;
    Ok(OperatorRaidTrigger {
        world: context.world,
        channel: context.channel,
        generation: context.generation,
        reset_epoch: context.reset_epoch,
        bundle_digest: context.bundle_digest,
        key,
        firing_id,
    })
}

type Due = (
    String,
    String,
    String,
    String,
    sqlx::types::Json<Revisions>,
    i64,
    String,
    i64,
);

/// Called by the native World scheduler. The Game control owner must
/// provision the independent stage before this worker can discover it.
pub(in crate::node) async fn fire_due(context: &Context<'_, '_, '_>) -> Result<(), Reply> {
    if !context.schedule_enabled {
        return Ok(());
    }
    let mut holder = match context.root.checkout_ready().checkout_outcome() {
        CheckoutOutcome::Acquired(holder) => holder,
        CheckoutOutcome::Busy(_) => return Err(refused(E::AdmBusy)),
        CheckoutOutcome::Failed(error) => {
            return Err(refused(
                if matches!(error, DurabilityError::RootTaskFailed) {
                    E::AdmTargetUnavailable
                } else {
                    E::AdmInternal
                },
            ));
        }
    };
    let mut tx = holder.begin().await.map_err(read_error)?;
    sqlx::query("SET LOCAL lock_timeout = '100ms'")
        .execute(&mut *tx)
        .await
        .map_err(read_error)?;
    let due: Option<Due> = sqlx::query_as("SELECT * FROM game_raid_operator_due($1::text::uuid)")
        .bind(uuid_text(context.world.as_bytes()))
        .fetch_optional(&mut *tx)
        .await
        .map_err(read_error)?;
    let Some((
        schedule_id,
        stage_id,
        raid_key,
        reset_epoch,
        selected,
        revision,
        agent,
        owner_epoch,
    )) = due
    else {
        return Ok(());
    };
    let key = ProductionKey::new(&raid_key).map_err(internal)?;
    let execution = EffectStageExecution {
        stage_id: &stage_id,
        authorization_revision: revision,
        agent_id: &agent,
        owner_epoch,
        operation: OPERATION,
        observed_revision_digest: "",
    };
    let plan = if reset_epoch == context.reset_epoch.to_string()
        && context.allowlist.iter().any(|allowed| allowed == &raid_key)
    {
        context
            .root
            .prepare_reserved_operator_raid(
                &mut tx,
                context.character,
                context.node,
                &context.catalogue,
                proposal(context, &key, &stage_id)?,
                &schedule_id,
            )
            .await
    } else {
        Err(OperatorRaidTriggerError::StaleBinding)
    };
    match plan {
        Ok(mut plan) => {
            let channels = channel_revisions(plan.targets());
            let current = revision_cut(
                &plan,
                &raid_key,
                URL_SAFE_NO_PAD.encode(context.bundle_digest),
                &channels,
            )?;
            let observed = current.digest().map_err(internal)?;
            let execution = EffectStageExecution {
                observed_revision_digest: &observed,
                ..execution
            };
            let decision = begin_effect_stage(plan.connection(), &execution)
                .await
                .map_err(read_error)?;
            match decision {
                Some(EffectStageDecision::Authorized { stage }) => {
                    let targets =
                        authority_targets(&uuid_text(context.world.as_bytes()), &channels);
                    if stage["stage_id"].as_str() != Some(stage_id.as_str())
                        || stage["params"]["raid_key"].as_str() != Some(raid_key.as_str())
                        || stage["targets"] != Value::Array(targets)
                    {
                        return Err(refused(E::AdmPreviewStale));
                    }
                    let firing_id = uuid_text(&plan.firing().map_err(store_error)?.firing_id);
                    plan.apply().await.map_err(store_error)?;
                    if commit_effect_stage(&mut tx, &execution, &json!({"firing_id": firing_id}))
                        .await
                        .map_err(read_error)?
                        .is_none()
                    {
                        return Err(refused(E::AdmExpired));
                    }
                }
                Some(
                    EffectStageDecision::Committed { .. } | EffectStageDecision::Refused { .. },
                ) => {}
                None => return Ok(()),
            }
        }
        Err(OperatorRaidTriggerError::Busy) => return Ok(()),
        Err(OperatorRaidTriggerError::Store(error)) => return Err(store_error(error)),
        Err(_) => {
            let stale = digest(&("oteryn:adm-raid-schedule:unavailable:v1", &selected.0))
                .map_err(internal)?;
            let execution = EffectStageExecution {
                observed_revision_digest: &stale,
                ..execution
            };
            if !matches!(
                begin_effect_stage(&mut tx, &execution)
                    .await
                    .map_err(read_error)?,
                Some(EffectStageDecision::Refused { .. } | EffectStageDecision::Committed { .. })
            ) {
                return Ok(());
            }
        }
    }
    settle(&mut tx, &schedule_id).await?;
    tx.commit().await.map_err(|error| {
        if authority_deadline_elapsed(&error) {
            refused(E::AdmExpired)
        } else {
            Reply::IssuedUnknown
        }
    })?;
    Ok(())
}

async fn settle(tx: &mut PgConnection, schedule: &str) -> Result<(), Reply> {
    sqlx::query(
        "UPDATE game_raid_operator_reservations SET settled=true WHERE schedule_id=$1::text::uuid",
    )
    .bind(schedule)
    .execute(tx)
    .await
    .map_err(read_error)?;
    Ok(())
}

fn internal(_: impl std::fmt::Debug) -> Reply {
    refused(E::AdmInternal)
}
