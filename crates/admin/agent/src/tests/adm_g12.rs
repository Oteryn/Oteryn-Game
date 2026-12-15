use super::*;
use crate::{
    config::NodeAdminConfig,
    verifier::{self, Decision, Evidence},
};

fn fixture() -> Result<Request, WireError> {
    let vector = parse_json(include_bytes!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/market.offer.cancel.request.json"
    ))?;
    assert_eq!(vector["clock"], NOW);
    Ok(serde_json::from_value(vector["request"].clone())?)
}

fn market_policy(request: &Request) -> Result<Policy, WireError> {
    let world = request.target.world_id.as_deref().ok_or("fixture World")?;
    Policy::parse(&format!(
        r#"{}
[operations."market.offer.cancel"]
min_risk_class = "R2"
allowed_permissions = ["game.economy.moderate"]
worlds = ["{world}"]
"#,
        policy_text()
    ))
}

#[tokio::test]
async fn adm_g12_market_cancel_has_no_dispatch_before_owner_activation() -> Result<(), WireError> {
    let request = fixture()?;
    let mut agent = channel::agent()?;
    let world = request.target.world_id.clone().ok_or("fixture World")?;
    agent.config.worlds = vec![world.clone()];
    let node_id = "01909b22-2b1a-78e1-8409-09538a52e148".to_owned();
    agent.config.nodes = vec![node_id.clone()];
    agent.config.node_admin = Some(NodeAdminConfig {
        socket_path: "/run/oteryn/admin.sock".into(),
        world_id: world,
        node_id,
        node_uid: 1,
    });
    for policy in [agent.policy.clone(), market_policy(&request)?] {
        agent.policy = policy;
        let response = agent
            .process(&request)
            .await
            .map_err(|code| format!("agent failed before refusal: {code:?}"))?;
        assert_eq!(response.status, Status::Rejected);
        assert_eq!(
            response.error.map(|error| (error.code, error.retryable)),
            Some((ErrorCode::AdmUnknownOperation, false))
        );
        assert!(response.result.is_none());
        assert!(response.dry_run_preview.is_none());
    }
    Ok(())
}

#[test]
fn adm_g12_market_cancel_signed_request_uses_shared_verifier_controls() -> Result<(), WireError> {
    let request = fixture()?;
    let policy = market_policy(&request)?;
    let advertised = [request.operation.clone()].into();
    let check = |request: &Request, evidence: &Evidence, now| {
        verifier::verify(request, &policy, &advertised, evidence, now)
    };
    let evidence = Evidence::default();
    let Ok(Decision::Execute { params_digest }) = check(&request, &evidence, NOW) else {
        return Err("signed Market cancellation fixture refused".into());
    };
    assert!(matches!(
        check(&request, &evidence, NOW + 60),
        Err(ErrorCode::AdmExpired)
    ));

    for (mut bad_request, expected) in [
        (
            Request {
                params: json!({"offer_id": 1}),
                ..request.clone()
            },
            ErrorCode::AdmInvalidParams,
        ),
        (
            Request {
                target: Target {
                    world_id: Some("01909b22-2b1a-78e1-8409-09538a52e149".into()),
                    ..request.target.clone()
                },
                ..request.clone()
            },
            ErrorCode::AdmForbidden,
        ),
        (
            Request {
                reason: None,
                ..request.clone()
            },
            ErrorCode::AdmControlMissing,
        ),
    ] {
        resign(&mut bad_request)?;
        assert!(matches!(check(&bad_request, &evidence, NOW), Err(code) if code == expected));
    }

    let results = parse_json(include_bytes!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/market.offer.cancel.results.json"
    ))?;
    let mut recorded = response(&request);
    recorded.result = Some(OperationResult::MarketOfferCancel(serde_json::from_value(
        results[0].clone(),
    )?));
    let prior = Some((params_digest.clone(), recorded));
    let Ok(Decision::Recorded(retained)) = verifier::idempotency(&params_digest, prior.as_ref())
    else {
        return Err("exact Market binding failed to resolve its retained result".into());
    };
    assert_eq!(serde_json::to_value(retained.result)?, results[0]);
    let changed = digest(&json!({"offer_id": "01909b22-2b1a-78e1-8409-09538a52e150"}))?;
    assert!(matches!(
        verifier::idempotency(&changed, prior.as_ref()),
        Err(ErrorCode::AdmIdempotencyConflict)
    ));
    Ok(())
}

#[test]
fn adm_g12_market_cancel_raised_risk_rejects_a_stale_preview_digest() -> Result<(), WireError> {
    let mut request = fixture()?;
    let mut policy = market_policy(&request)?;
    policy
        .operations
        .get_mut(&request.operation)
        .ok_or("Market policy missing")?
        .min_risk_class = RiskClass::R4;
    let advertised = [request.operation.clone()].into();
    request.risk_class = RiskClass::R4;
    request.actor.step_up_at = Some(request.actor.mfa_at.clone());
    request.approvals = vec![Approval {
        admin_id: "a-29".into(),
        approved_at: request.actor.mfa_at.clone(),
        approval_id: "019a5620-0000-7000-8000-000000000342".into(),
    }];
    let prior_digest = digest(&json!({"remaining": 5}))?;
    request.params["preview_digest"] = json!(prior_digest);
    resign(&mut request)?;

    for (observed_digest, expected) in [
        (prior_digest, None),
        (
            digest(&json!({"remaining": 4}))?,
            Some(ErrorCode::AdmPreviewStale),
        ),
    ] {
        let verified = verifier::verify(
            &request,
            &policy,
            &advertised,
            &Evidence {
                preview_digest: Some(observed_digest),
                ..Evidence::default()
            },
            NOW,
        );
        assert_eq!(verified.err(), expected);
    }
    Ok(())
}
