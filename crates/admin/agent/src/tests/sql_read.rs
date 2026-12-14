use super::*;
use crate::{channel::Agent, policy::OperationPolicy};
use oteryn_admin_contracts::ErrorCode as E;

pub(super) const WORLD: &str = "019a5620-0000-7000-8000-000000000030";
pub(super) const SQL: &str = "SELECT character_id, name, level FROM admin_read.sql_characters";

pub(super) fn enable_sql_read<T, S, C>(agent: &mut Agent<T, S, C>) {
    agent.config.worlds = vec![WORLD.into()];
    agent.policy.operations.insert(
        "db.query.read".into(),
        OperationPolicy {
            min_risk_class: RiskClass::R1,
            allowed_permissions: ["game.db.query".into()].into(),
            worlds: [WORLD.into()].into(),
        },
    );
}

pub(super) fn sql_request(nonce: u8, sql: &str) -> Result<Request, WireError> {
    let mut request = request()?;
    request.operation = "db.query.read".into();
    request.risk_class = RiskClass::R1;
    request.actor.permission = "game.db.query".into();
    request.target.world_id = Some(WORLD.into());
    request.params = json!({"sql":sql});
    request.request_id = format!("019a5620-0000-7000-8000-0000000001{nonce:02x}");
    request.admin_operation_id = request.request_id.clone();
    request.nonce = URL_SAFE_NO_PAD.encode([nonce; 16]);
    resign(&mut request)?;
    Ok(request)
}

#[tokio::test]
async fn sql_read_is_off_by_default_and_guards_before_db_acquisition() -> Result<(), WireError> {
    let mut agent = channel::agent()?;
    let request = sql_request(42, "SELECT name FROM public.game_character_roots")?;
    let response = agent
        .process(&request)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        response.error.ok_or("expected disabled operation")?.code,
        E::AdmUnknownOperation
    );

    enable_sql_read(&mut agent);
    let response = agent
        .process(&request)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        response.error.ok_or("expected guard refusal")?.code,
        E::AdmInvalidParams
    );

    let request = sql_request(43, SQL)?;
    let response = agent
        .process(&request)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        response.error.ok_or("expected missing read route")?.code,
        E::AdmTargetUnavailable
    );
    Ok(())
}

#[tokio::test]
async fn sql_read_v1_refusal_fixtures_and_scope_use_production_driver() -> Result<(), WireError> {
    #[derive(serde::Deserialize)]
    struct Refusal {
        sql: String,
        code: E,
        retryable: bool,
    }
    let refusals: Vec<Refusal> = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g15/db.query.read.refusals.json"
    ))?;
    let mut agent = channel::agent()?;
    enable_sql_read(&mut agent);
    for (nonce, expected) in (1..).zip(refusals) {
        let request = sql_request(nonce, &expected.sql)?;
        let response = agent
            .process(&request)
            .await
            .map_err(|e| format!("{e:?}"))?;
        assert!(response.result.is_none() && response.dry_run_preview.is_none());
        let error = response.error.ok_or("missing refusal")?;
        assert_eq!(error.code, expected.code, "{}", expected.sql);
        assert_eq!(error.retryable, expected.retryable, "{}", expected.sql);
    }

    let mut wrong_scope = sql_request(30, SQL)?;
    wrong_scope.target.world_id = Some("019a5620-0000-7000-8000-000000000050".into());
    let mut wrong_permission = sql_request(31, SQL)?;
    wrong_permission.actor.permission = "game.db.read".into();
    let mut expired = sql_request(32, SQL)?;
    expired.expires_at = expired.issued_at.clone();
    let mut dry_run = sql_request(33, SQL)?;
    dry_run.dry_run = true;
    let mut preview = sql_request(34, SQL)?;
    preview.params["preview_digest"] = json!("outdated");
    for (mut request, expected) in [
        (wrong_scope, E::AdmForbidden),
        (wrong_permission, E::AdmForbidden),
        (expired, E::AdmExpired),
        (dry_run, E::AdmInvalidParams),
        (preview, E::AdmInvalidParams),
    ] {
        resign(&mut request)?;
        let response = agent
            .process(&request)
            .await
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(response.error.ok_or("missing error")?.code, expected);
        assert!(response.result.is_none() && response.dry_run_preview.is_none());
    }
    Ok(())
}
