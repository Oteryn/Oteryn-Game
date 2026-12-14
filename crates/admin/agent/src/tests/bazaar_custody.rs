use super::*;

const OPERATION: &str = "bazaar.custody.status.get";
const WORLD: &str = "019a5620-0000-7000-8000-000000000011";
const SELLER: &str = "019a5620-0000-7000-8000-000000000041";
const LISTING: &str = "019a5620-0000-7000-8000-000000000051";
const ITEM: &str = "019a5620-0000-7000-8000-000000000061";
const FIXTURE: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-14-a/custody-status.json"
);

fn custody_request() -> Result<Request, WireError> {
    let mut request = request()?;
    request.operation = OPERATION.into();
    request.risk_class = RiskClass::R1;
    request.actor.permission = "game.bazaar.custody.read".into();
    request.target = serde_json::from_value(json!({"world_id": WORLD, "account_ref": SELLER}))?;
    request.params = json!({"listing_id": LISTING, "item_instance_id": ITEM});
    resign(&mut request)?;
    Ok(request)
}

#[tokio::test]
async fn bazaar_custody_read_is_off_without_local_policy() -> Result<(), WireError> {
    let mut agent = channel::agent()?;
    let actual = agent.process(&custody_request()?).await.map_err(debug)?;
    assert_eq!(
        actual.error.map(|e| e.code),
        Some(ErrorCode::AdmUnknownOperation)
    );
    Ok(())
}

#[tokio::test]
async fn bazaar_custody_read_refuses_invalid_scope_and_expiry_before_reading()
-> Result<(), WireError> {
    let mut agent = channel::agent()?;
    agent.config.worlds = vec![WORLD.into()];
    agent.policy = Policy::parse(&format!(
        "{}\n[operations.\"{OPERATION}\"]\nmin_risk_class = \"R1\"\nallowed_permissions = [\"game.bazaar.custody.read\"]\nworlds = [\"{WORLD}\"]\n",
        policy_text(),
    ))?;
    let request = custody_request()?;
    for (index, expected) in [
        ErrorCode::AdmInvalidParams,
        ErrorCode::AdmForbidden,
        ErrorCode::AdmExpired,
        ErrorCode::AdmTargetUnavailable,
    ]
    .into_iter()
    .enumerate()
    {
        let mut request = request.clone();
        request.nonce = URL_SAFE_NO_PAD.encode([index as u8; 16]);
        match expected {
            ErrorCode::AdmInvalidParams => request.params["seller_account_id"] = json!(SELLER),
            ErrorCode::AdmForbidden => request.actor.permission = "game.ops.read".into(),
            ErrorCode::AdmExpired => request.expires_at = request.issued_at.clone(),
            _ => {}
        }
        resign(&mut request)?;
        let actual = agent.process(&request).await.map_err(debug)?;
        assert_eq!(actual.error.map(|e| e.code), Some(expected));
    }
    Ok(())
}

#[tokio::test]
async fn bazaar_custody_read_with_stricter_policy_cannot_bypass_preview() -> Result<(), WireError> {
    let mut agent = channel::agent()?;
    agent.config.worlds = vec![WORLD.into()];
    agent.policy = Policy::parse(&format!(
        "{}\n[operations.\"{OPERATION}\"]\nmin_risk_class = \"R4\"\nallowed_permissions = [\"game.bazaar.custody.read\"]\nworlds = [\"{WORLD}\"]\n",
        policy_text(),
    ))?;
    let mut request = custody_request()?;
    request.risk_class = RiskClass::R4;
    request.actor.step_up_at = Some(request.issued_at.clone());
    request.reason = Some(Reason {
        code: "CUSTODY_REVIEW".into(),
        text: "Review the listing custody evidence".into(),
        ticket_ref: Some("BAZAAR-140".into()),
    });
    request.approvals.push(Approval {
        admin_id: "a-18".into(),
        approved_at: request.issued_at.clone(),
        approval_id: "approval-14a".into(),
    });
    resign(&mut request)?;
    let actual = agent.process(&request).await.map_err(debug)?;
    assert_eq!(
        actual.error.map(|e| e.code),
        Some(ErrorCode::AdmPreviewStale)
    );
    Ok(())
}

fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

#[test]
fn bazaar_custody_signed_fixtures_match_closed_version_one_wire() -> Result<(), WireError> {
    let fixture = parse_json(FIXTURE.as_bytes())?;
    let operation = Operation::parse(OPERATION).ok_or("Bazaar R1 operation missing")?;
    assert!(operation.supports_version(1));
    assert!(!operation.supports_version(2));
    assert_eq!(fixture["result_schema_version"], 1);
    let platform_policy = Policy::parse(fixture["policy_toml"].as_str().ok_or("fixture policy")?)?;
    let platform_key = platform_policy.signers[0]
        .key()
        .ok_or("fixture Platform key")?;
    let game_key: [u8; 32] = URL_SAFE_NO_PAD
        .decode(
            fixture["game_result_public_key"]
                .as_str()
                .ok_or("fixture Game key")?,
        )?
        .try_into()
        .map_err(|_| "incorrect fixture result key length")?;
    let game_key = ed25519_dalek::VerifyingKey::from_bytes(&game_key)?;
    for sample in [&fixture, &fixture["historical_character"]] {
        let request: Request = serde_json::from_value(sample["request"].clone())?;
        let response: Response = serde_json::from_value(sample["succeeded"].clone())?;
        operation.validate_target(&request.target)?;
        operation.validate_versioned_params(request.operation_version, &request.params)?;
        operation.validate_result(&sample["succeeded"]["result"])?;
        verify_signature(&request, &request.signature, &platform_key)?;
        verify_signature(&response, &response.signature, &game_key)?;
        assert_eq!(response.status, Status::Succeeded);
        assert_eq!(request.admin_operation_id, response.admin_operation_id);
        assert!(matches!(
            response.result,
            Some(OperationResult::BazaarCustodyStatusGet(_))
        ));
        let mut unexpected = sample["succeeded"]["result"].clone();
        unexpected["seller_account_id"] = json!(SELLER);
        assert!(operation.validate_result(&unexpected).is_err());
    }
    for (code, result) in fixture["refusals"]
        .as_object()
        .ok_or("missing refusal fixtures")?
    {
        let response: Response = serde_json::from_value(result.clone())?;
        verify_signature(&response, &response.signature, &game_key)?;
        let error = response.error.ok_or("fixture refusal has no error")?;
        assert_eq!(json!(error.code), code.as_str());
        assert_eq!(error.retryable, error.code.retryable());
        assert_eq!(
            response.status,
            if error.code == ErrorCode::AdmExpired {
                Status::Expired
            } else {
                Status::Rejected
            }
        );
        assert!(response.result.is_none());
    }
    Ok(())
}
