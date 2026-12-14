use oteryn_admin_contracts::{ErrorCode, WireError};
use serde_json::json;

#[test]
fn analytics_all_seven_validate_parameters_and_reject_unanswerable_snapshots()
-> Result<(), WireError> {
    for (id, filters) in [
        ("gold_sources_sinks", json!({"source":"ADMIN"})),
        ("gold_supply", json!({})),
        ("item_supply_by_type", json!({"item_type_id":3031})),
        ("market_price_series", json!({"item_type_id":3031})),
        ("market_volume", json!({})),
        ("npc_trade_flow", json!({"npc_type_id":"npc.test"})),
        ("top_wealth", json!({"limit":10})),
    ] {
        let valid = json!({"query_id":id,"params":filters,"from":"2026-11-05T00:00:00Z","to":"2026-11-06T00:00:00Z","grain":"day"});
        assert!(
            crate::read::analytics::validate(&valid, super::NOW).is_ok(),
            "{id}"
        );
        for (field, value) in [
            ("from", json!("bad")),
            ("to", json!("2026-11-04T00:00:00Z")),
            ("grain", json!("week")),
            ("params", json!({"unknown":1})),
        ] {
            let mut invalid = valid.clone();
            invalid[field] = value;
            assert!(
                crate::read::analytics::validate(&invalid, super::NOW).is_err(),
                "{id}:{field}"
            );
        }
        let mut old = valid.clone();
        old["to"] = json!("2026-11-05T01:00:00Z");
        if ["gold_supply", "item_supply_by_type", "top_wealth"].contains(&id) {
            assert_eq!(
                crate::read::analytics::validate(&old, super::NOW).err(),
                Some(ErrorCode::AdmInvalidParams)
            );
        }
    }
    let source = json!({"query_id":"gold_sources_sinks","params":{"source":false},"from":"2026-11-05T00:00:00Z","to":"2026-11-06T00:00:00Z","grain":"day"});
    assert_eq!(
        crate::read::analytics::validate(&source, super::NOW).err(),
        Some(ErrorCode::AdmInvalidParams)
    );
    Ok(())
}

#[test]
fn analytics_six_results_enforce_frozen_row_types_and_decimal_bounds() -> Result<(), WireError> {
    use oteryn_admin_contracts::{EconomyContext, Operation};
    let cases = [
        (
            "gold_supply",
            json!({}),
            json!({"bucket_start":"2026-11-05T00:00:00Z","gold":"9007199254740993"}),
        ),
        (
            "item_supply_by_type",
            json!({}),
            json!({"bucket_start":"2026-11-05T00:00:00Z","item_type_id":3031,"quantity":"4"}),
        ),
        (
            "market_price_series",
            json!({"item_type_id":3031}),
            json!({"bucket_start":"2026-11-05T00:00:00Z","item_type_id":3031,"min_unit_price_gold":"1","median_unit_price_gold":"2","max_unit_price_gold":"3"}),
        ),
        (
            "market_volume",
            json!({}),
            json!({"bucket_start":"2026-11-05T00:00:00Z","item_type_id":3031,"trade_count":"1","quantity":"4","gold_volume":"20"}),
        ),
        (
            "npc_trade_flow",
            json!({}),
            json!({"bucket_start":"2026-11-05T00:00:00Z","npc_type_id":"npc.test","item_type_id":2854,"items_bought_from_npc":"150","items_sold_to_npc":"0","gold_paid_to_npc":"300","gold_received_from_npc":"0"}),
        ),
        (
            "top_wealth",
            json!({"limit":1}),
            json!({"rank":1,"analytics_actor_id":"pseudonym","gold":"54"}),
        ),
    ];
    for (id, filters, row) in cases {
        let params = json!({"query_id":id,"params":filters,"from":"2026-11-05T00:00:00Z","to":"2026-11-06T00:00:00Z","grain":"day"});
        let context = EconomyContext {
            world_id: "world".into(),
            world_age_days: 10,
            active_characters: None,
            ruleset_revision: "r1".into(),
            content_revision: "c1".into(),
        };
        let result = crate::read::analytics::build_result(
            id,
            &params,
            None,
            context.clone(),
            vec![row.clone()],
        )
        .map_err(|e| format!("{e:?}"))?;
        Operation::AnalyticsQuery.validate_result(&serde_json::to_value(result)?)?;
        let amount = match id {
            "gold_supply" | "top_wealth" => "gold",
            "item_supply_by_type" => "quantity",
            "market_price_series" => "min_unit_price_gold",
            "market_volume" => "trade_count",
            _ => "items_bought_from_npc",
        };
        let mut bad_decimal = row.clone();
        bad_decimal[amount] = json!("-1");
        assert!(
            crate::read::analytics::build_result(
                id,
                &params,
                None,
                context.clone(),
                vec![bad_decimal]
            )
            .is_err()
        );
        let mut bad = row.clone();
        bad["unexpected"] = json!(true);
        assert!(
            crate::read::analytics::build_result(id, &params, None, context.clone(), vec![bad])
                .is_err()
        );
        assert!(
            crate::read::analytics::build_result(
                id,
                &params,
                None,
                context,
                vec![row.clone(); 10001]
            )
            .is_err()
        );
    }
    Ok(())
}

#[test]
fn analytics_range_limit_and_context_config_are_checked() -> Result<(), WireError> {
    let params = json!({"query_id":"market_volume","params":{},"from":"2020-01-01T00:00:00Z","to":"2026-11-06T00:00:00Z","grain":"day"});
    assert!(crate::read::analytics::validate(&params, super::NOW).is_err());
    let example = include_str!("../../../../../docs/contracts/admin-control/v1/agent.example.toml");
    let invalid = format!(
        "{example}\n[analytics_worlds.\"w-example\"]\nlaunched_at=\"invalid\"\nruleset_revision=\"r\"\ncontent_revision=\"c\"\n"
    );
    assert!(crate::config::Config::parse(&invalid).is_err());
    let world = "019a5620-0000-7000-8000-000000000011";
    let configured = format!(
        "{}\n[analytics_worlds.\"{world}\"]\nlaunched_at=\"2020-01-01T00:00:00Z\"\nruleset_revision=\"rules-1\"\ncontent_revision=\"content-1\"\n",
        example.replace("w-example", world)
    );
    assert!(crate::config::Config::parse(&configured).is_ok());
    for invalid in [
        configured.replace("rules-1", ""),
        configured.replace("2020-01-01T00:00:00Z", "bad"),
    ] {
        assert!(crate::config::Config::parse(&invalid).is_err());
    }
    Ok(())
}

#[test]
fn top_wealth_verification_requires_r1_even_with_r0_policy() -> Result<(), WireError> {
    use oteryn_admin_contracts::{Operation, RiskClass};
    let mut policy = super::policy()?;
    let op = Operation::AnalyticsQuery;
    policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R0,
            allowed_permissions: [op.permission().into()].into(),
            worlds: ["w-antica".into()].into(),
        },
    );
    let mut r = super::request()?;
    r.operation = op.name().into();
    r.target.world_id = Some("w-antica".into());
    r.actor.permission = op.permission().into();
    r.params = json!({"query_id":"top_wealth","params":{"limit":10},"from":"2026-11-05T00:00:00Z","to":"2026-11-06T00:00:00Z","grain":"day"});
    super::resign(&mut r)?;
    assert_eq!(
        crate::verifier::verify(
            &r,
            &policy,
            &crate::channel::advertised(),
            &crate::verifier::Evidence::default(),
            super::NOW
        )
        .err(),
        Some(ErrorCode::AdmRiskClassMismatch)
    );
    r.risk_class = RiskClass::R1;
    super::resign(&mut r)?;
    assert!(
        crate::verifier::verify(
            &r,
            &policy,
            &crate::channel::advertised(),
            &crate::verifier::Evidence::default(),
            super::NOW
        )
        .is_ok()
    );
    Ok(())
}

#[test]
fn alert_ack_verification_accepts_command_retry_with_new_request_id() -> Result<(), WireError> {
    use oteryn_admin_contracts::{Kind, Operation, RiskClass};
    let mut policy = super::policy()?;
    let op = Operation::OpsAlertsAck;
    policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R2,
            allowed_permissions: [op.permission().into()].into(),
            worlds: ["w-antica".into()].into(),
        },
    );
    let mut r = super::request()?;
    r.operation = op.name().into();
    r.kind = Kind::Command;
    r.risk_class = RiskClass::R2;
    r.target.world_id = Some("w-antica".into());
    r.actor.permission = op.permission().into();
    r.reason = Some(serde_json::from_value(
        json!({"code":"OPS","text":"test acknowledgement","ticket_ref":null}),
    )?);
    r.params = json!({"alert_id":uuid::Uuid::now_v7().to_string()});
    r.request_id = uuid::Uuid::now_v7().to_string();
    super::resign(&mut r)?;
    assert!(
        crate::verifier::verify(
            &r,
            &policy,
            &crate::channel::advertised(),
            &crate::verifier::Evidence::default(),
            super::NOW
        )
        .is_ok()
    );
    r.kind = Kind::Query;
    super::resign(&mut r)?;
    assert_eq!(
        crate::verifier::verify(
            &r,
            &policy,
            &crate::channel::advertised(),
            &crate::verifier::Evidence::default(),
            super::NOW
        )
        .err(),
        Some(ErrorCode::AdmInvalidParams)
    );
    Ok(())
}

#[test]
fn unadvertised_command_envelope_is_still_rejected() -> Result<(), WireError> {
    use oteryn_admin_contracts::{Kind, Operation, RiskClass};
    let mut policy = super::policy()?;
    let op = Operation::WorldSaveNow;
    policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: ["w-antica".into()].into(),
        },
    );
    let mut r = super::request()?;
    r.operation = op.name().into();
    r.kind = Kind::Command;
    r.risk_class = RiskClass::R2;
    r.target.world_id = Some("w-antica".into());
    r.actor.permission = op.permission().into();
    r.reason = Some(serde_json::from_value(
        json!({"code":"OPS","text":"test command","ticket_ref":null}),
    )?);
    super::resign(&mut r)?;
    assert!(!crate::channel::advertised().contains(op.name()));
    assert_eq!(
        crate::verifier::verify(
            &r,
            &policy,
            &crate::channel::advertised(),
            &crate::verifier::Evidence::default(),
            super::NOW
        )
        .err(),
        Some(ErrorCode::AdmUnknownOperation)
    );
    Ok(())
}

#[test]
fn alert_ack_below_r2_is_rejected_even_with_r0_policy() -> Result<(), WireError> {
    use oteryn_admin_contracts::{Kind, Operation, RiskClass};
    let mut policy = super::policy()?;
    let op = Operation::OpsAlertsAck;
    policy.operations.insert(
        op.name().into(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R0,
            allowed_permissions: [op.permission().into()].into(),
            worlds: ["w-antica".into()].into(),
        },
    );
    let mut r = super::request()?;
    r.operation = op.name().into();
    r.kind = Kind::Command;
    r.risk_class = RiskClass::R1;
    r.target.world_id = Some("w-antica".into());
    r.actor.permission = op.permission().into();
    r.params = json!({"alert_id":uuid::Uuid::now_v7().to_string()});
    super::resign(&mut r)?;
    assert_eq!(
        crate::verifier::verify(
            &r,
            &policy,
            &crate::channel::advertised(),
            &crate::verifier::Evidence::default(),
            super::NOW
        )
        .err(),
        Some(ErrorCode::AdmRiskClassMismatch)
    );
    Ok(())
}

#[test]
fn wealth_identity_depends_on_private_key_world_and_utc_epoch() -> Result<(), WireError> {
    use crate::read::analytics::wealth_actor_id;
    use uuid::Uuid;
    let key = super::key();
    let other_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    let world = Uuid::from_u128(1);
    let character = Uuid::from_u128(2);
    let pseudonym =
        |key, world, at| wealth_actor_id(key, world, character, at).map_err(|e| format!("{e:?}"));
    let id = pseudonym(&key, world, 0)?;
    assert_eq!(id, pseudonym(&key, world, 86_399)?);
    assert_ne!(id, pseudonym(&key, world, 86_400)?);
    assert_ne!(id, pseudonym(&other_key, world, 0)?);
    assert_ne!(id, pseudonym(&key, Uuid::from_u128(3), 0)?);
    Ok(())
}
