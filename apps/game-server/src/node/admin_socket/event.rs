//! GPO-11 event control. This release has one transition: CANCEL of a reserved raid. The database
//! owns the plan, the fences and the write. The socket shapes the preview and the receipt.
use super::{E, Reply, Scope, bind_effect_preview, read_error, refused, write_error};
use oteryn_admin_contracts::{
    Effect, EventAction, EventControlParams, EventControlResult, EventPlan, NodeResult, Preview,
    PreviewImpact, Request, RiskClass,
};
use oteryn_gameplay_durability::admin_effects::{Attempt, AuthorityError, authorize_effect};
use serde::Deserialize;
use serde_json::Value;
use sqlx::{PgConnection, types::Json};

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
    tx: &mut PgConnection,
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
    let Json(resolved): Json<Resolved> =
        sqlx::query_scalar("SELECT public.game_event_control_plan_v1($1)")
            .bind(Json(request_json))
            .fetch_one(&mut *tx)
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
        .map_err(|error| match error {
            AuthorityError::Forbidden => refused(E::AdmForbidden),
            AuthorityError::Expired => refused(E::AdmExpired),
            AuthorityError::Database(error) => read_error(error),
        })?;
    let digest = bind_effect_preview(tx, request, impact).await?;
    let effects = effects(&plan).ok_or_else(|| refused(E::AdmInternal))?;
    Ok((
        NodeResult::WorldEventControl(EventControlResult::Preview { plan }),
        Some(Preview { effects, digest }),
    ))
}

fn validate(request: &Request, params: &EventControlParams) -> Result<(), E> {
    match params.action {
        EventAction::Cancel => {}
        EventAction::Start => return Err(E::EventTransitionInvalid),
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
    fn gpo_11_only_an_r4_cancel_of_the_whole_world_reaches_the_database()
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
        for (pointer, value, expected) in [
            ("/params/action", json!("START"), E::EventTransitionInvalid),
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
