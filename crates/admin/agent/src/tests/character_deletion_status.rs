use super::*;

const OPERATION: &str = "character.deletion.status.get";
const WORLD: &str = "019a5620-0000-7000-8000-000000000011";
const CHARACTER: &str = "019a5620-0000-7000-8000-000000000012";
const ACCOUNT: &str = "019a5620-0000-7000-8000-000000000013";
const SCHEDULE: &str = "019a5620-0000-7000-8000-000000000014";
const PERMISSION: &str = "game.player.deletion.status.read";

fn deletion_request() -> Result<Request, WireError> {
    let mut r = request()?;
    r.operation = OPERATION.into();
    r.risk_class = RiskClass::R1;
    r.actor.permission = PERMISSION.into();
    r.target.world_id = Some(WORLD.into());
    r.target.character_id = Some(CHARACTER.into());
    r.target.account_ref = Some(ACCOUNT.into());
    r.params = serde_json::json!({"schedule_operation_id": SCHEDULE, "case_ref":"case-17"});
    resign(&mut r)?;
    Ok(r)
}

fn enable(a: &mut Agent<FakeTransport, MemoryStore, FixedClock>) -> Result<(), WireError> {
    a.policy = Policy::parse(&format!(
        "{}\n[operations.\"{OPERATION}\"]\nmin_risk_class = \"R1\"\nallowed_permissions = [\"{PERMISSION}\"]\nworlds = [\"{WORLD}\"]\n",
        policy_text()
    ))?;
    a.config.worlds.push(WORLD.into());
    Ok(())
}

#[tokio::test]
async fn deletion_status_is_disabled_by_default_and_reports_unavailable_evidence_when_enabled()
-> Result<(), WireError> {
    let mut a = agent()?;
    let r = deletion_request()?;
    a.hello().await.map_err(|code| format!("{code:?}"))?;
    assert_eq!(
        a.process(&r)
            .await
            .map_err(|code| format!("{code:?}"))?
            .error
            .ok_or("disabled")?
            .code,
        E::AdmUnknownOperation
    );
    enable(&mut a)?;
    a.hello().await.map_err(|code| format!("{code:?}"))?;
    {
        let calls = a.transport.calls.lock().map_err(|_| "poisoned transport")?;
        let offered: Vec<_> = calls
            .iter()
            .filter(|(endpoint, _)| endpoint == "hello")
            .map(|(_, body)| {
                body["operations"].as_array().is_some_and(|ops| {
                    ops.contains(&serde_json::json!({"operation": OPERATION, "version": 1}))
                })
            })
            .collect();
        assert_eq!(offered, [false, true]);
    }
    assert_eq!(
        serde_json::to_value(a.process(&r).await.map_err(|code| format!("{code:?}"))?)?["error"]["code"],
        "DELETION_STATUS_UNAVAILABLE"
    );
    Ok(())
}

#[tokio::test]
async fn deletion_status_rejects_bad_input_wrong_permission_and_expired_window()
-> Result<(), WireError> {
    let mut a = agent()?;
    enable(&mut a)?;
    let mut r = deletion_request()?;
    r.params["channel_id"] = serde_json::json!(WORLD);
    resign(&mut r)?;
    assert_eq!(
        a.process(&r)
            .await
            .map_err(|code| format!("{code:?}"))?
            .error
            .ok_or("invalid")?
            .code,
        E::AdmInvalidParams
    );

    r = deletion_request()?;
    r.nonce = URL_SAFE_NO_PAD.encode([2; 16]);
    r.actor.permission = "game.player.read".into();
    resign(&mut r)?;
    assert_eq!(
        a.process(&r)
            .await
            .map_err(|code| format!("{code:?}"))?
            .error
            .ok_or("permission")?
            .code,
        E::AdmForbidden
    );

    r = deletion_request()?;
    r.issued_at = "2026-11-05T11:59:59Z".into();
    r.expires_at = "2026-11-05T12:00:00Z".into();
    resign(&mut r)?;
    assert_eq!(
        a.process(&r)
            .await
            .map_err(|code| format!("{code:?}"))?
            .error
            .ok_or("expired")?
            .code,
        E::AdmExpired
    );
    Ok(())
}

#[tokio::test]
async fn deletion_status_with_a_locally_raised_r4_gate_refuses_stale_preview()
-> Result<(), WireError> {
    let mut a = agent()?;
    enable(&mut a)?;
    a.policy
        .operations
        .get_mut(OPERATION)
        .ok_or("policy missing")?
        .min_risk_class = RiskClass::R4;
    let mut r = deletion_request()?;
    r.risk_class = RiskClass::R4;
    r.actor.step_up_at = Some(r.issued_at.clone());
    r.reason = Some(Reason {
        code: "case-review".into(),
        text: "Review deletion status".into(),
        ticket_ref: Some("case-17".into()),
    });
    r.approvals.push(Approval {
        admin_id: "a-18".into(),
        approved_at: r.issued_at.clone(),
        approval_id: "approval-1".into(),
    });
    resign(&mut r)?;
    let refusal = a.process(&r).await.map_err(|code| format!("{code:?}"))?;
    assert_eq!(
        refusal.error.ok_or("stale preview")?.code,
        E::AdmPreviewStale
    );
    Ok(())
}

#[test]
fn deletion_status_fixtures_are_signed_and_result_variants_are_closed() -> Result<(), WireError> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/contracts/admin-control/v1/fixtures/gpo-6");
    let test_key = key().verifying_key();
    let op = Operation::parse(OPERATION).ok_or("missing status operation")?;
    let request = deletion_request()?;

    for fixture in std::fs::read_dir(path)? {
        let fixture = fixture?;
        let body = parse_json(&std::fs::read(fixture.path())?)?;
        let signature = body["signature"]
            .as_str()
            .ok_or("missing fixture signature")?;
        verify_signature(&body, signature, &test_key)?;
        if fixture.file_name() == "request.json" {
            assert_eq!(canonical(&request)?, canonical(&body)?);
            op.validate_versioned_params(request.operation_version, &request.params)?;
            op.validate_target(&request.target)?;
            continue;
        }
        let response: Response = serde_json::from_value(body.clone())?;
        assert_eq!(response.request_id, request.request_id);
        assert_eq!(response.admin_operation_id, request.admin_operation_id);
        assert_eq!(canonical(&response)?, canonical(&body)?);
        assert!(response.dry_run_preview.is_none());
        if let Some(error) = response.error {
            assert_eq!(error.retryable, error.code.retryable());
            assert!(response.result.is_none());
        } else {
            let mut result = body["result"].clone();
            op.validate_result(&result)?;
            result["character_name"] = serde_json::json!("Redwood Vale");
            assert!(op.validate_result(&result).is_err());
        }
    }
    Ok(())
}
