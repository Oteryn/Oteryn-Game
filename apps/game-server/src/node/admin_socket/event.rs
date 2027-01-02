//! GPO-11 event control: START of a raid and CANCEL of a reserved one. The database owns the plan,
//! the fences and the write of a CANCEL. A START is one more firing of the native raid scheduler,
//! through the same owner as `world.raid.trigger`. The socket shapes the preview and the receipt.
use super::raid::{auth_error, plan_error, store_error};
use super::{E, Reply, Scope, bind_effect_preview, read_error, refused, uuid_bytes, write_error};
use crate::durability::raid_schedule::{OperatorRaidTriggerError, PreparedOperatorRaid};
use crate::node::uuid_text;
use oteryn_admin_contracts::{
    Effect, EventAction, EventChannelTarget, EventControlParams, EventControlResult, EventImpact,
    EventPlan, EventState, NodeResult, Preview, PreviewImpact, Request, RiskClass,
};
use oteryn_gameplay_durability::admin_effects::{Attempt, authorize_effect};
use serde::Deserialize;
use serde_json::Value;
use sqlx::{PgConnection, PgTransaction, types::Json};

/// The bound of `EventPlan::targets`.
const MAX_CHANNELS: usize = 12;

#[derive(Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
enum Resolved {
    Plan {
        plan: Box<EventPlan>,
        targets: Vec<Value>,
    },
    NotIssued {
        code: E,
    },
}

#[derive(Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
enum Cancellation {
    Cancelled { decision: Value },
    NotIssued { code: E },
}

pub(super) async fn control(
    tx: &mut PgTransaction<'_>,
    scope: &Scope<'_>,
    request: &Request,
    request_json: &Value,
    params: &EventControlParams,
    attempt: Attempt,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    if attempt != Attempt::Registered {
        return Err(refused(E::AdmForbidden));
    }
    validate(request, params).map_err(refused)?;
    if params.action == EventAction::Start {
        return start(tx, scope, request, request_json, params).await;
    }
    let Json(resolved): Json<Resolved> =
        sqlx::query_scalar("SELECT public.game_event_control_plan_v1($1)")
            .bind(Json(request_json))
            .fetch_one(&mut **tx)
            .await
            .map_err(read_error)?;
    let (plan, targets) = match resolved {
        Resolved::Plan { plan, targets } if plan.world_id.as_str() == scope.world => {
            (plan, targets)
        }
        Resolved::Plan { .. } => return Err(Reply::ReadFailed),
        Resolved::NotIssued { code } => return Err(refused(code)),
    };
    let impact = PreviewImpact::WorldEvent {
        plan: plan.as_ref().clone(),
    };
    if !request.dry_run {
        bind_effect_preview(tx, request, impact).await?;
        return cancel(tx, request_json).await;
    }

    authorize_effect(tx, request_json, &targets)
        .await
        .map_err(auth_error)?;
    let digest = bind_effect_preview(tx, request, impact).await?;
    let effects = effects(&plan).ok_or_else(|| refused(E::AdmInternal))?;
    Ok((
        NodeResult::WorldEventControl(EventControlResult::Preview { plan }),
        Some(Preview { effects, digest }),
    ))
}

fn validate(request: &Request, params: &EventControlParams) -> Result<(), E> {
    match params.action {
        EventAction::Cancel | EventAction::Start => {}
        EventAction::Stop => return Err(E::EventCleanupUnsafe),
    }
    if request.risk_class != RiskClass::R4 {
        return Err(E::AdmRiskClassMismatch);
    }
    if params.channel_id.is_some() {
        return Err(E::AdmInvalidParams);
    }
    if request
        .reason
        .as_ref()
        .and_then(|reason| reason.ticket_ref.as_deref())
        .is_none_or(|ticket| ticket.trim().is_empty())
    {
        return Err(E::AdmControlMissing);
    }
    Ok(())
}

/// The schedule moves one revision. The frozen Channels keep their owner generation.
fn effects(plan: &EventPlan) -> Option<Vec<Effect>> {
    let after = plan.state_revision.parse::<u64>().ok()?.checked_add(1)?;
    let mut effects = vec![Effect {
        aggregate: "event_instance".into(),
        id: plan.event_instance_id.as_str().into(),
        before_revision: Some(plan.state_revision.clone()),
        after_revision: Some(after.to_string()),
    }];
    effects.extend(plan.targets.iter().map(|target| Effect {
        aggregate: "event_channel".into(),
        id: target.channel_id.as_str().into(),
        before_revision: Some(target.owner_generation.clone()),
        after_revision: Some(target.owner_generation.clone()),
    }));
    Some(effects)
}

/// Start one new firing of a raid now. The operator names the identity of the firing, so a console
/// can follow it in the instance list from the moment it commits.
async fn start(
    tx: &mut PgTransaction<'_>,
    scope: &Scope<'_>,
    request: &Request,
    request_json: &Value,
    params: &EventControlParams,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    let context = scope
        .raid
        .as_ref()
        .ok_or_else(|| refused(E::EventDefinitionUnapproved))?;
    let firing_id = uuid_bytes(params.event_instance_id.as_str())
        .ok_or_else(|| refused(E::AdmInvalidParams))?;
    let mut prepared = context
        .prepare_event(tx, &params.event_definition_id, firing_id)
        .await
        .map_err(start_error)?;
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM public.game_world_raid_firings
                         WHERE firing_id=encode($1,'hex')::uuid)",
    )
    .bind(firing_id.as_slice())
    .fetch_one(prepared.connection())
    .await
    .map_err(read_error)?;
    if used {
        return Err(refused(E::EventTransitionInvalid));
    }
    // The operator chose from a list. A preview of anything else conflicts with the schedule, and
    // an execution of it no longer matches what was approved.
    if params.definition_revision != context.definition_revision()
        || params.expected_state_revision != prepared.before().revision.to_string()
        || !fits(params, &prepared)?
    {
        return Err(refused(if request.dry_run {
            E::EventScheduleConflict
        } else {
            E::AdmPreviewStale
        }));
    }
    let (plan, transitioned_at_ms) = start_plan(&scope.world, params, &prepared)?;
    let mut targets = vec![request_json["target"].clone()];
    targets.extend(plan.targets.iter().map(|frozen| {
        let mut target = request_json["target"].clone();
        target["channel_id"] = frozen.channel_id.as_str().into();
        target
    }));
    let impact = PreviewImpact::WorldEvent { plan: plan.clone() };
    if request.dry_run {
        authorize_effect(prepared.connection(), request_json, &targets)
            .await
            .map_err(auth_error)?;
        let digest = bind_effect_preview(prepared.connection(), request, impact).await?;
        let effects = effects(&plan).ok_or_else(|| refused(E::AdmInternal))?;
        return Ok((
            NodeResult::WorldEventControl(EventControlResult::Preview {
                plan: Box::new(plan),
            }),
            Some(Preview { effects, digest }),
        ));
    }
    bind_effect_preview(prepared.connection(), request, impact).await?;
    authorize_effect(prepared.connection(), request_json, &targets)
        .await
        .map_err(auth_error)?;
    let state_revision = prepared.after().revision.to_string();
    prepared.apply().await.map_err(store_error)?;
    Ok((
        NodeResult::WorldEventControl(EventControlResult::Transitioned {
            world_id: plan.world_id,
            event_instance_id: plan.event_instance_id,
            event_definition_id: plan.event_definition_id,
            definition_revision: plan.definition_revision,
            old_state: plan.old_state,
            new_state: plan.new_state,
            state_revision,
            transitioned_at_ms,
        }),
        None,
    ))
}

/// Whether the whole firing, from its start to its deadline, lies in the approved window.
fn fits(
    params: &EventControlParams,
    prepared: &PreparedOperatorRaid<'_, '_>,
) -> Result<bool, Reply> {
    let bound = |text: &str| {
        text.parse::<i64>()
            .map_err(|_| refused(E::AdmInvalidParams))
    };
    let starts = bound(&params.schedule_window.starts_at_ms)?;
    let ends = bound(&params.schedule_window.ends_at_ms)?;
    let firing = prepared.firing().map_err(store_error)?;
    Ok(starts <= firing.fired_at_ms && firing.deadline_ms <= ends)
}

/// The plan both actors approve, and the time of the transition. The clock moves between preview
/// and execution, so the plan holds the approved window and not the exact start.
fn start_plan(
    world: &str,
    params: &EventControlParams,
    prepared: &PreparedOperatorRaid<'_, '_>,
) -> Result<(EventPlan, String), Reply> {
    let internal = || refused(E::AdmInternal);
    if prepared.targets().len() > MAX_CHANNELS {
        return Err(refused(E::AdmLimitExceeded));
    }
    let now_ms = prepared.after().last_fired_at_ms.ok_or_else(internal)?;
    let firing = prepared.firing().map_err(store_error)?;
    let targets = prepared
        .targets()
        .iter()
        .map(|target| {
            Ok(EventChannelTarget {
                channel_id: uuid_text(target.channel.as_bytes())
                    .try_into()
                    .map_err(|_| internal())?,
                owner_generation: target.generation.get().to_string(),
            })
        })
        .collect::<Result<_, Reply>>()?;
    let plan = EventPlan {
        action: EventAction::Start,
        risk_class: RiskClass::R4,
        world_id: world.to_owned().try_into().map_err(|_| internal())?,
        event_instance_id: params.event_instance_id.clone(),
        event_definition_id: params.event_definition_id.clone(),
        definition_revision: params.definition_revision.clone(),
        state_revision: prepared.before().revision.to_string(),
        reset_epoch: prepared.before().reset_epoch.to_string(),
        schedule_window: params.schedule_window.clone(),
        targets,
        old_state: EventState::NotStarted,
        // An early first wave gets its warning time first, so such a raid is reserved, not running.
        new_state: if firing.fired_at_ms > now_ms {
            EventState::Scheduled
        } else {
            EventState::Running
        },
        reward_impact: EventImpact::Definition,
        cleanup_impact: EventImpact::Definition,
    };
    Ok((plan, now_ms.to_string()))
}

fn start_error(error: OperatorRaidTriggerError) -> Reply {
    match error {
        OperatorRaidTriggerError::UnknownRaid => refused(E::EventDefinitionUnapproved),
        OperatorRaidTriggerError::Ineligible => refused(E::EventTransitionInvalid),
        OperatorRaidTriggerError::StaleBinding => refused(E::WorldNotReady),
        error => plan_error(error),
    }
}

async fn cancel(
    tx: &mut PgConnection,
    request: &Value,
) -> Result<(NodeResult, Option<Preview>), Reply> {
    let Json(outcome): Json<Cancellation> =
        sqlx::query_scalar("SELECT public.game_event_control_cancel_v1($1)")
            .bind(Json(request))
            .fetch_one(tx)
            .await
            .map_err(write_error)?;
    let mut decision = match outcome {
        Cancellation::Cancelled { decision } => decision,
        Cancellation::NotIssued { code } => return Err(refused(code)),
    };
    decision["kind"] = "transitioned".into();
    let result: EventControlResult =
        serde_json::from_value(decision).map_err(|_| refused(E::AdmInternal))?;
    Ok((NodeResult::WorldEventControl(result), None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn gpo_11_only_an_r4_start_or_cancel_of_the_whole_world_is_executed()
    -> Result<(), serde_json::Error> {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-11/world-event-control.v1.json"
        ))?;
        let check = |pointer: &str, value: Value| -> Result<Result<(), E>, serde_json::Error> {
            let mut request = fixture["preview_request"].clone();
            if let Some(member) = request.pointer_mut(pointer) {
                *member = value;
            }
            let params: EventControlParams = serde_json::from_value(request["params"].clone())?;
            Ok(validate(&serde_json::from_value(request)?, &params))
        };
        assert_eq!(check("/dry_run", json!(true))?, Ok(()));
        assert_eq!(check("/params/action", json!("START"))?, Ok(()));
        for (pointer, value, expected) in [
            ("/params/action", json!("STOP"), E::EventCleanupUnsafe),
            ("/risk_class", json!("R3"), E::AdmRiskClassMismatch),
            ("/reason/ticket_ref", json!(" "), E::AdmControlMissing),
        ] {
            assert_eq!(check(pointer, value)?, Err(expected), "{pointer}");
        }
        let plan: EventPlan =
            serde_json::from_value(fixture["preview_response"]["result"]["plan"].clone())?;
        assert_eq!(
            serde_json::to_value(effects(&plan))?,
            fixture["preview_response"]["dry_run_preview"]["effects"]
        );
        Ok(())
    }
}
