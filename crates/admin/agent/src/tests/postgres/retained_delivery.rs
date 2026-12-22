use super::read_executors::{ACCOUNT, CHARACTER, WORLD, validate_schema};
use super::sanctions::{command, refresh_delivery, setup};
use super::*;
use crate::{
    config::EnvironmentTrust,
    policy::{Environment, OperationPolicy},
};
use serde_json::Value;

#[test]
fn postgres_strict_fresh_delivery_resolves_retained_adm4_results() -> Result<(), WireError> {
    run_optional(retained_deliveries)
}

async fn retained_deliveries(pool: &sqlx::PgPool) -> Result<(), WireError> {
    use Operation::*;
    let mut agent = setup(pool).await?;
    agent.signing_key = ed25519_dalek::SigningKey::from_bytes(&[13; 32]);
    let public_key = agent.signing_key.verifying_key();
    agent.policy.environment = Some(Environment::Test);
    agent.config.environment_trust = Some(EnvironmentTrust {
        environment: Environment::Test,
        public_key,
        not_before: NOW,
        not_after: NOW + 120,
    });
    agent.policy.operations.insert(
        OpsAlertsAck.name().into(),
        OperationPolicy {
            min_risk_class: OpsAlertsAck.minimum(),
            allowed_permissions: [OpsAlertsAck.permission().into()].into(),
            worlds: [WORLD.into()].into(),
        },
    );

    let alert = uuid::Uuid::now_v7().to_string();
    sqlx::query(
        "INSERT INTO admin_diagnostic_alerts(alert_id,kind,opened_at,world_id)
                 VALUES($1::uuid,'lag',now(),$2::uuid)",
    )
    .bind(&alert)
    .bind(WORLD)
    .execute(pool)
    .await?;
    let char_stream = uuid::Uuid::now_v7().to_string();
    let account_stream = uuid::Uuid::now_v7().to_string();
    let mute_stream = uuid::Uuid::now_v7().to_string();
    let audit = uuid::Uuid::now_v7().to_string();
    let now: i64 = sqlx::query_scalar("SELECT game_platform_enforcement_now_ms()")
        .fetch_one(pool)
        .await?;
    let character = json!({"world_id": WORLD, "character_id": CHARACTER});
    let account = json!({"account_ref": ACCOUNT});
    let ban = |stream: &str| json!({"sanction_stream_id":stream, "decision_revision":1, "effective_at_ms":now});
    let revoke = |stream: &str, profile: &str, prior: u32| {
        json!({
            "sanction_stream_id":stream, "profile":profile,
            "decision_revision":prior+1, "prior_decision_revision":prior
        })
    };
    let mute = |apply: bool| {
        json!({
            "sanction_stream_id":mute_stream, "decision_revision":if apply { 1 } else { 2 },
            "effective_at_ms":apply.then_some(now), "expires_at_ms":apply.then_some(now+60000),
            "account_id":ACCOUNT, "character_id":CHARACTER, "intent":if apply { "APPLY" } else { "REVOKE" },
            "profile":"MUTE", "command_version":1, "prior_decision_revision":(!apply).then_some(1),
            "policy_revision":1, "reason_code":42, "decided_at_ms":now, "audit_ref":audit, "correlation_id":audit
        })
    };
    let schema: Value = serde_json::from_str(&schemas()?["result.schema.json"])?;
    for (op, target, params, status) in [
        (
            OpsAlertsAck,
            json!({}),
            json!({"alert_id":alert}),
            "succeeded",
        ),
        (
            SanctionBanCharacter,
            character.clone(),
            ban(&char_stream),
            "succeeded",
        ),
        (
            SanctionBanAccount,
            account.clone(),
            ban(&account_stream),
            "succeeded",
        ),
        (
            SanctionRevoke,
            character.clone(),
            revoke(&char_stream, "ban_character", 2),
            "rejected",
        ),
        (
            SanctionRevoke,
            character.clone(),
            revoke(&char_stream, "ban_character", 1),
            "succeeded",
        ),
        (
            SanctionRevoke,
            account,
            revoke(&account_stream, "ban_account", 1),
            "succeeded",
        ),
        (SanctionMute, character.clone(), mute(true), "succeeded"),
        (SanctionUnmute, character.clone(), mute(false), "succeeded"),
        (
            SanctionNotationAdd,
            character,
            json!({"note":"Staff history"}),
            "succeeded",
        ),
    ] {
        let original = command(op, target, params)?;
        agent.deliver(json!([&original])).await.map_err(code)?;
        let [receipt] = agent
            .transport
            .take_results()
            .map_err(code)?
            .try_into()
            .map_err(|posts: Vec<Value>| {
                format!(
                    "{} original delivery produced {} results",
                    op.name(),
                    posts.len()
                )
            })?;
        assert_eq!(receipt["status"], status, "{receipt}");
        assert_eq!(receipt["request_id"], original.request_id);
        let evidence = historical_evidence(pool, &original).await?;
        assert_eq!(evidence["retained"], receipt);
        assert_eq!(evidence["ledger"].as_array().map(Vec::len), Some(1));
        if op.is_sanction_write() {
            assert!(evidence["enforcement"].is_object());
            assert_eq!(evidence["outbox"].as_array().map(Vec::len), Some(1));
        } else {
            assert!(evidence["alert"]["acknowledged_at"].is_string());
        }

        let mut retry = original.clone();
        refresh_delivery(&mut retry);
        resign(&mut retry)?;
        let expires_at =
            crate::policy::timestamp(&retry.expires_at).ok_or("invalid test expiry")?;
        agent.transport.result_ack = Some(json!({"status":"accepted"}));
        agent.deliver(json!([&retry])).await.map_err(code)?;
        let body: Value =
            sqlx::query_scalar("SELECT body FROM admin_result_delivery WHERE request_id=$1::uuid")
                .bind(&retry.request_id)
                .fetch_one(pool)
                .await?;
        assert_eq!(
            body["request_id"],
            retry.request_id,
            "{} pinned the original receipt to the fresh journal",
            op.name()
        );
        let assert_disposition = |posts: Vec<Value>, expired: bool| -> Result<(), WireError> {
            assert_eq!(
                posts.len(),
                1,
                "{} fresh delivery results: {posts:?}",
                op.name()
            );
            let post = &posts[0];
            validate_schema(&schema, &schema, post);
            assert_eq!(post["request_id"], retry.request_id);
            assert_eq!(post["admin_operation_id"], original.admin_operation_id);
            let (status, error) = if expired {
                ("expired", "ADM_EXPIRED")
            } else {
                ("rejected", "ADM_IDEMPOTENCY_CONFLICT")
            };
            assert_eq!(
                post["status"],
                status,
                "{} fresh delivery: {post}",
                op.name()
            );
            assert_eq!(post["error"]["code"], error);
            assert_eq!(post["error"]["retryable"], false);
            assert!(post["result"].is_null());
            assert!(post["game_ledger_id"].is_null());
            let completed_at = post["completed_at"]
                .as_str()
                .and_then(crate::policy::timestamp)
                .ok_or("missing completion time")?;
            assert_eq!(completed_at >= expires_at, expired);
            verify_signature(
                post,
                post["signature"].as_str().ok_or("missing signature")?,
                &public_key,
            )?;
            Ok(())
        };
        assert_disposition(agent.transport.take_results().map_err(code)?, false)?;

        // A saved conflict still replays after expiry. A missing or mismatched
        // body needs a disposition with the time at which it is first rebuilt.
        for (saved, now, expired) in [
            (Some(&body), expires_at + 1, false),
            (None, NOW, false),
            (Some(&receipt), NOW, false),
            (None, expires_at + 1, true),
            (Some(&receipt), expires_at, true),
        ] {
            agent.clock.0 = now;
            // Bodies written before the identity registry could be missing or
            // mismatched; its guard (4155) refuses to rebuild that state today.
            let mut legacy = pool.begin().await?;
            sqlx::query("ALTER TABLE admin_result_delivery DISABLE TRIGGER admin_identity_journal_immutable")
                .execute(&mut *legacy)
                .await?;
            sqlx::query(
                "UPDATE admin_result_delivery SET body=$2,retry_at=clock_timestamp()
                         WHERE request_id=$1::uuid",
            )
            .bind(&retry.request_id)
            .bind(saved)
            .execute(&mut *legacy)
            .await?;
            sqlx::query(
                "ALTER TABLE admin_result_delivery ENABLE TRIGGER admin_identity_journal_immutable",
            )
            .execute(&mut *legacy)
            .await?;
            legacy.commit().await?;
            agent.reconcile().await.map_err(code)?;
            assert_disposition(agent.transport.take_results().map_err(code)?, expired)?;
            let stored: Value = sqlx::query_scalar(
                "SELECT body FROM admin_result_delivery WHERE request_id=$1::uuid",
            )
            .bind(&retry.request_id)
            .fetch_one(pool)
            .await?;
            assert_eq!(stored["request_id"], retry.request_id);
            assert_eq!(stored["admin_operation_id"], original.admin_operation_id);
        }

        agent.transport.result_ack = None;
        sqlx::query(
            "UPDATE admin_result_delivery SET retry_at=clock_timestamp() WHERE request_id=$1::uuid",
        )
        .bind(&retry.request_id)
        .execute(pool)
        .await?;
        agent.reconcile().await.map_err(code)?;
        assert_disposition(agent.transport.take_results().map_err(code)?, true)?;
        let pending: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM admin_result_delivery WHERE request_id=$1::uuid AND retry_at <> 'infinity')",
        )
        .bind(&retry.request_id)
        .fetch_one(pool)
        .await?;
        assert!(!pending);
        assert_eq!(historical_evidence(pool, &original).await?, evidence);
        agent.clock.0 = NOW;
        eprintln!(
            "strict fresh delivery and reconciliation before and after expiry: {} ({status})",
            op.name()
        );
    }
    Ok(())
}

async fn historical_evidence(pool: &sqlx::PgPool, request: &Request) -> Result<Value, sqlx::Error> {
    sqlx::query_scalar("SELECT jsonb_build_object(
        'retained', (SELECT result FROM admin_idempotency WHERE admin_operation_id=$1::uuid),
        'ledger', (SELECT jsonb_agg(to_jsonb(l) ORDER BY ledger_id) FROM admin_command_ledger l WHERE admin_operation_id=$1::uuid),
        'enforcement', (SELECT to_jsonb(r) FROM game_platform_enforcement_receipts r WHERE operation_id=$1::uuid),
        'outbox', (SELECT jsonb_agg(to_jsonb(o) ORDER BY receipt_revision) FROM game_platform_enforcement_result_outbox o WHERE operation_id=$1::uuid),
        'stream', (SELECT to_jsonb(s) FROM game_platform_enforcement_streams s WHERE sanction_stream_id=$2::uuid),
        'alert', (SELECT to_jsonb(a) FROM admin_diagnostic_alerts a WHERE alert_id=$3::uuid))")
        .bind(&request.admin_operation_id)
        .bind(request.params["sanction_stream_id"].as_str().or_else(|| {
            (request.operation == Operation::SanctionNotationAdd.name()).then_some(request.admin_operation_id.as_str())
        }))
        .bind(request.params["alert_id"].as_str())
        .fetch_one(pool).await
}
