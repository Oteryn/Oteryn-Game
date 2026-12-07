use super::{GmGrantParams, StatsSetParams, ValueChangeImpact};
use crate::{ErrorCode, WireError, parse_json};
use serde_json::{Value, json};

const STATS: &[u8] = include_bytes!(
    "../../../../docs/contracts/admin-control/v1/fixtures/adm-g10/player.stats.set.vectors.json"
);
const GM: &[u8] = include_bytes!(
    "../../../../docs/contracts/admin-control/v1/fixtures/adm-g10/player.gm.grant.vectors.json"
);

fn fixture_payload(bytes: &[u8], case: &str) -> Result<Value, WireError> {
    Ok(parse_json(bytes)?["cases"][case]["request"]["params"].clone())
}

#[test]
fn stats_params_accept_signed_fixture_and_reject_closed_payload_violations() -> Result<(), WireError>
{
    let valid = fixture_payload(STATS, "success")?;
    assert_eq!(
        serde_json::to_value(
            StatsSetParams::decode(valid.clone()).map_err(|_| "stats fixture refused")?
        )?,
        valid
    );
    assert_eq!(
        StatsSetParams::decode(fixture_payload(STATS, "invalid_params")?),
        Err(ErrorCode::AdmInvalidParams)
    );
    for changes in [
        json!({}),
        json!({"skills": {"axe": null}}),
        json!({"skills": {"axe": {"level": 1000, "tries": "9223372036854775808"}}}),
        json!({"skills": {"axe": {"level": 9, "tries": "0"}}}),
        json!({"stamina_minutes": 2521}),
        json!({"mana": null}),
        json!({"blessings": ["second", "first"]}),
    ] {
        let mut params = valid.clone();
        params["changes"] = changes;
        assert_eq!(
            StatsSetParams::decode(params),
            Err(ErrorCode::AdmInvalidParams)
        );
    }
    Ok(())
}

#[test]
fn gm_params_accept_signed_fixture_and_reject_closed_payload_violations() -> Result<(), WireError> {
    let valid = fixture_payload(GM, "success")?;
    assert_eq!(
        serde_json::to_value(
            GmGrantParams::decode(valid.clone()).map_err(|_| "GM fixture refused")?
        )?,
        valid
    );
    assert_eq!(
        GmGrantParams::decode(fixture_payload(GM, "invalid_params")?),
        Err(ErrorCode::AdmInvalidParams)
    );
    for (field, value) in [
        ("role", json!("ADMIN")),
        ("principal", json!("operator with spaces")),
        ("preview_digest", Value::Null),
        ("grant_expires_at", json!("2026-11-05T20:00:00+00:00")),
    ] {
        let mut params = valid.clone();
        params[field] = value;
        assert_eq!(
            GmGrantParams::decode(params),
            Err(ErrorCode::AdmInvalidParams)
        );
    }
    Ok(())
}

#[test]
fn g10_signed_vectors_match_production_preview_contract() -> Result<(), WireError> {
    use crate::{EffectPreview, Request, Response, Status, digest, parse_json, verify_signature};
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use ed25519_dalek::VerifyingKey;
    fn key(vector: &Value, label: &str) -> Result<VerifyingKey, WireError> {
        let bytes = URL_SAFE_NO_PAD.decode(vector[label].as_str().ok_or("missing fixture key")?)?;
        let bytes: [u8; 32] = bytes.try_into().map_err(|_| "incorrect key length")?;
        Ok(VerifyingKey::from_bytes(&bytes)?)
    }
    for bytes in [STATS, GM] {
        let vector = parse_json(bytes)?;
        let request_key = key(&vector, "platform_public_key")?;
        let response_key = key(&vector, "game_public_key")?;
        let cases = vector["cases"].as_object().ok_or("missing cases")?;
        for case in cases.values().filter(|case| case.get("response").is_some()) {
            let request: Request = serde_json::from_value(case["request"].clone())?;
            let response: Response = serde_json::from_value(case["response"].clone())?;
            verify_signature(&request, &request.signature, &request_key)?;
            verify_signature(&response, &response.signature, &response_key)?;
        }
        let preview = &vector["cases"]["preview"];
        let artifact: EffectPreview<ValueChangeImpact> =
            serde_json::from_value(vector["preview_digest_input"].clone())?;
        let actual = artifact.digest()?;
        assert_eq!(preview["response"]["dry_run_preview"]["digest"], actual);
        let execution: Request =
            serde_json::from_value(vector["cases"]["success"]["request"].clone())?;
        artifact
            .require_match(&execution)
            .map_err(|_| "matching preview was refused")?;
        let mut changed = vector["preview_digest_input"].clone();
        changed["impact"] = vector["cases"]["stale_preview"]["current_impact"].clone();
        let changed: EffectPreview<ValueChangeImpact> = serde_json::from_value(changed)?;
        assert_eq!(
            changed.require_match(&execution),
            Err(ErrorCode::AdmPreviewStale)
        );

        let conflict: Request =
            serde_json::from_value(vector["cases"]["conflicting_reuse"]["request"].clone())?;
        assert_eq!(execution.admin_operation_id, conflict.admin_operation_id);
        assert_ne!(
            crate::effect_command_digest(&conflict)?,
            crate::effect_command_digest(&execution)?
        );
        assert_ne!(digest(&conflict.params)?, digest(&execution.params)?);
        let preview_response: Response = serde_json::from_value(preview["response"].clone())?;
        assert_eq!(preview_response.status, Status::Succeeded);
        assert!(preview_response.result.is_none());
    }
    Ok(())
}
