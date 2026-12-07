use super::{GmGrantParams, StatsSetParams};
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
