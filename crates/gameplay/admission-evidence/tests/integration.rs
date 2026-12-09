use oteryn_gameplay_admission_evidence::{
    Facts, InvalidWire, Request, Response, decode_response, encode_request,
};

const ACCOUNT_ID: &str = "01890f4e-7c00-7000-8000-000000000001";

#[test]
fn fresh_account_request_preserves_json_string_bindings() -> Result<(), InvalidWire> {
    let request = Request::Account {
        recovery: false,
        account_id: ACCOUNT_ID,
        purpose: "security\"\\\n",
        scope: "café",
    };

    assert_eq!(
        encode_request(&request)?,
        concat!(
            r#"{"version":1,"operation":"ReadAccountSecurityV1","#,
            r#""account_id":"01890f4e-7c00-7000-8000-000000000001","#,
            r#""purpose":"security\"\\\u000a","scope":"café"}"#,
        ),
    );
    Ok(())
}

#[test]
fn recovery_observation_decodes_bound_account_facts() -> Result<(), InvalidWire> {
    let request = Request::Account {
        recovery: true,
        account_id: ACCOUNT_ID,
        purpose: "platform_security",
        scope: "existing_actor_recovery",
    };
    let raw = br#"
        {
            "version": 2,
            "operation": "ReadRecoveryAccountSecurityV2",
            "result": "observed",
            "source_authority": "platform\u002Dprimary",
            "source_revision": "37",
            "decision_identity": "37",
            "source_observed_at": "1700000123",
            "clock_uncertainty_seconds": "19",
            "account_id": "01890f4e-7c00-7000-8000-000000000001",
            "purpose": "platform_security",
            "scope": "existing_actor_recovery",
            "allowed": false,
            "minimum_valid_generation": "8"
        }
    "#;

    assert_eq!(
        decode_response(&request, "different-authority", raw),
        Err(InvalidWire),
    );

    let Response::Observed(observation) = decode_response(&request, "platform-primary", raw)?
    else {
        return Err(InvalidWire);
    };
    assert_eq!(observation.source_authority.as_str(), "platform-primary");
    assert_eq!(
        format!("{:?}", observation.source_authority),
        "\"platform-primary\""
    );
    assert_eq!(observation.source_revision, 37);
    assert_eq!(observation.decision_identity.as_str(), "37");
    assert_eq!(observation.source_observed_at, 1_700_000_123);
    assert_eq!(observation.clock_uncertainty_seconds, 19);
    assert_eq!(
        observation.facts,
        Facts::Account {
            allowed: false,
            minimum_valid_generation: 8,
        },
    );
    Ok(())
}
