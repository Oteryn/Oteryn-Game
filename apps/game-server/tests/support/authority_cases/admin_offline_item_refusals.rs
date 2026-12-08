//! Exercise the offline CLI's item-window and terminal-refusal boundaries.
#![cfg(feature = "test-support")]

use super::admin_character_placement::{advance_recovery_file, run_case};
use super::gpo_9_confiscation::{AGENT, REQUEST, register_item_execution};
use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, WORLD, id};
use oteryn_admin_contracts::{ErrorCode as E, NodeAdminReply, NodeAdminRequest, Request, sign};
use production_server::node::{
    OfflineCharacterAdminReply, execute_offline_character_admin, uuid_text,
};
use serde_json::Value;
use sqlx::types::{Json, Uuid};

const CONFISCATION_EXECUTION: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/confiscation.execute.request.json"
);
const COMPENSATION_PREVIEW: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/compensation.request.json"
);
const COMPENSATION_EXECUTION: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-9/compensation.execute.request.json"
);
const STATS_VECTORS: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g10/player.stats.set.vectors.json"
);

async fn enable_offline_item_attempts(h: &Harness) -> TestResult {
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT game_admin_replace_effect_authority('test',1,'[]')")
            .fetch_one(&h.pool)
            .await?
    );
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT game_admin_set_effect_owner($1,$2,1)")
            .bind(format!("world/{}", uuid_text(&id(WORLD))))
            .bind(AGENT)
            .fetch_one(&h.pool)
            .await?
    );
    Ok(())
}

async fn request(h: &Harness, source: &str, issued_offset: i32) -> TestResult<Request> {
    let mut request: Request = serde_json::from_str(source)?;
    request.request_id = Uuid::now_v7().to_string();
    request.admin_operation_id = Uuid::now_v7().to_string();
    request.target.world_id = Some(uuid_text(&id(WORLD)));
    (request.issued_at, request.expires_at, request.actor.step_up_at) = sqlx::query_as(
        r#"SELECT to_char(now+$1*interval '1 second',fmt),
                  to_char(now+interval '2 minutes',fmt),
                  to_char(now-interval '1 second',fmt)
           FROM (SELECT timezone('UTC',clock_timestamp()) now,'YYYY-MM-DD"T"HH24:MI:SS.US"Z"' fmt) t"#,
    )
    .bind(issued_offset)
    .fetch_one(&h.pool)
    .await?;
    request.signature = sign(&request, &ed25519_dalek::SigningKey::from_bytes(&[71; 32]))
        .map_err(fixture::debug)?;
    Ok(request)
}

#[test]
fn offline_item_and_stat_writes_refuse_unreconciled_recovery_fence() -> TestResult {
    run_case("item_stat_stale_recovery", async |h| {
        super::initialize_s2(&h.root, &h.node).await?;
        let scope = fixture::scope()?;
        fixture::publish_readiness_for_scope(&h.pool, &h.root, &h.node, 1, scope).await?;
        enable_offline_item_attempts(h).await?;
        advance_recovery_file(h)?;
        let seal = h.recovery.seal_current().map_err(fixture::debug)?;
        let vectors: Value = serde_json::from_str(STATS_VECTORS)?;
        let stats = vectors["cases"]["success"]["request"].to_string();
        let mut wrong = Vec::new();
        for source in [CONFISCATION_EXECUTION, COMPENSATION_EXECUTION, &stats] {
            let request = request(h, source, -1).await?;
            register_item_execution(&h.pool, &request).await?;
            let reply = execute_offline_character_admin(
                &h.root,
                NodeAdminRequest { agent_id: AGENT.into(), request: request.clone() },
                scope,
                &seal,
            ).await;
            let attempt: String = sqlx::query_scalar(
                "SELECT state FROM admin_effect_attempts WHERE request_id=$1::uuid",
            ).bind(&request.request_id).fetch_one(&h.pool).await?;
            if !matches!(reply, OfflineCharacterAdminReply::Node(NodeAdminReply::NotIssued { code: E::AdmTargetUnavailable }))
                || attempt != "pending"
            {
                wrong.push(format!("{}: {reply:?}, attempt {attempt}", request.operation));
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
        Ok(())
    })
}

#[test]
fn offline_item_refusal_allowlist_closes_every_terminal_code() -> TestResult {
    run_case("item_refusal_allowlist", async |h| {
        enable_offline_item_attempts(h).await?;
        let mut missing = Vec::new();
        for (source, reason) in [
            (CONFISCATION_EXECUTION, E::ItemCustodyMismatch),
            (COMPENSATION_EXECUTION, E::LossAllowanceExceeded),
            (COMPENSATION_EXECUTION, E::CorrectionAlreadyApplied),
            (COMPENSATION_EXECUTION, E::InvalidItemDefinition),
            (COMPENSATION_EXECUTION, E::ProvenanceUnverified),
            (REQUEST, E::AdmLimitExceeded),
            (CONFISCATION_EXECUTION, E::ItemHeldInEscrow),
            (COMPENSATION_EXECUTION, E::InventoryCapacity),
            (COMPENSATION_EXECUTION, E::QuantityLimit),
        ] {
            let request = request(h, source, -1).await?;
            register_item_execution(&h.pool, &request).await?;
            let reason = serde_json::to_value(reason)?;
            let mut tx = h.pool.begin().await?;
            // The owner exercises the allowlist directly. The CLI entry point
            // additionally requires proof of each refusal.
            let proof: Option<Value> = sqlx::query_scalar(
                "SELECT game_admin_resolve_effect_attempt(
                    c.issuer,c.operation_id,c.intent_digest,a.request_id,a.agent_id,a.owner_epoch,$3,false)
                 FROM admin_effect_attempts a JOIN admin_effect_commands c USING(operation_id)
                 WHERE a.request_id=($1->>'request_id')::uuid AND a.agent_id=$2 AND a.envelope=$1",
            )
            .bind(Json(&request))
            .bind(AGENT)
            .bind(reason.as_str())
            .fetch_one(&mut *tx)
            .await?;
            tx.commit().await?;
            let (state, receipt): (String, Option<Value>) = sqlx::query_as(
                "SELECT state,receipt FROM admin_effect_attempts WHERE request_id=$1::uuid",
            )
            .bind(&request.request_id)
            .fetch_one(&h.pool)
            .await?;
            if state == "pending" {
                missing.push(reason);
                continue;
            }
            let proof = proof.ok_or("missing close proof")?;
            assert_eq!(state, "no_effect");
            assert_eq!(proof["status"], "no_effect");
            assert_eq!(proof["receipt"]["reason"], reason);
            assert_eq!(receipt, Some(proof["receipt"].clone()));
        }
        assert!(missing.is_empty(), "still pending: {missing:?}");
        Ok(())
    })
}

#[test]
fn offline_item_terminal_refusal_migration_is_idempotent() -> TestResult {
    run_case("item_refusal_migration", async |h| {
        let migration = include_str!("../../../migrations/3693_admin_item_terminal_refusals.sql");
        let definition = "SELECT pg_get_functiondef(
            'game_admin_resolve_effect_attempt(text,uuid,text,uuid,text,bigint,text,boolean)'::regprocedure)";
        let before: String = sqlx::query_scalar(definition).fetch_one(&h.pool).await?;
        for _ in 0..2 {
            sqlx::raw_sql(migration).execute(&h.pool).await?;
            let current: String = sqlx::query_scalar(definition).fetch_one(&h.pool).await?;
            assert_eq!(current, before);
        }
        Ok(())
    })
}

#[test]
fn offline_item_windows_accept_30_seconds_and_refuse_31() -> TestResult {
    run_case("item_clock_window", async |h| {
        super::initialize_s2(&h.root, &h.node).await?;
        let scope = fixture::scope()?;
        fixture::publish_readiness_for_scope(&h.pool, &h.root, &h.node, 1, scope).await?;
        enable_offline_item_attempts(h).await?;
        let seal = h.recovery.seal_current().map_err(fixture::debug)?;
        let mut mismatches = Vec::new();
        for source in [
            REQUEST,
            CONFISCATION_EXECUTION,
            COMPENSATION_PREVIEW,
            COMPENSATION_EXECUTION,
        ] {
            for (offset, expected) in [(30, E::AdmForbidden), (31, E::AdmExpired)] {
                // At +30 the request must reach the downstream authority check.
                // The deliberately empty grants give a deterministic refusal.
                let request = request(h, source, offset).await?;
                register_item_execution(&h.pool, &request).await?;
                let label = format!(
                    "{} dry_run={} offset={offset}",
                    request.operation, request.dry_run
                );
                let reply = execute_offline_character_admin(
                    &h.root,
                    NodeAdminRequest {
                        agent_id: AGENT.into(),
                        request,
                    },
                    scope,
                    &seal,
                )
                .await;
                let actual = match &reply {
                    OfflineCharacterAdminReply::NoEffect(receipt) => Some(receipt.reason),
                    OfflineCharacterAdminReply::Node(NodeAdminReply::NotIssued { code }) => {
                        Some(*code)
                    }
                    _ => None,
                };
                if actual != Some(expected) {
                    mismatches.push(format!("{label}: expected {expected:?}, got {reply:?}"));
                }
            }
        }
        assert!(mismatches.is_empty(), "{mismatches:?}");
        Ok(())
    })
}
