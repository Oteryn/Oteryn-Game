//! ADM-03 stop, relaunch and delegation evidence (migrations 5200 and 5201).
#![cfg(target_os = "linux")]

use super::host_start_enqueue::{assert_denied, seed_launch, with_supervisor};
use super::*;
use crate::host_lifecycle::{RuntimeTarget, tests::evidence};
use serde_json::{Value, json};
use sqlx::types::Json;
use time::{Duration, OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

const AGENT: &str = "adm-01-agent";

struct Launch {
    binding: String,
    secret: [u8; 32],
    world: Uuid,
    channel: Uuid,
    node: Uuid,
}

impl Launch {
    async fn new(pool: &sqlx::PgPool) -> Result<Self, WireError> {
        let node = Uuid::now_v7();
        let launch = Self {
            binding: format!("host-test-{node}"),
            secret: [23; 32],
            world: Uuid::now_v7(),
            channel: Uuid::now_v7(),
            node,
        };
        seed_launch(pool, &launch.binding, &launch.secret).await?;
        Ok(launch)
    }

    fn scope(&self) -> (&str, Uuid, Uuid) {
        (&self.binding, self.world, self.channel)
    }

    fn target(&self) -> Result<RuntimeTarget, WireError> {
        Ok(serde_json::from_value(json!({
            "world_id": self.world,
            "channel_id": self.channel,
            "launch_binding": self.binding,
        }))?)
    }

    /// The runtime writers of these rows have their own tests.
    async fn run_node(&self, pool: &sqlx::PgPool, admission: Uuid) -> Result<(), WireError> {
        let mut tx = seed(pool).await?;
        sqlx::query(
            "INSERT INTO game_node_registrations
                (node_id, registration_revision, authorization_digest, launch_binding, state, registered_at)
             VALUES ($1, 1, sha256($2), $3, 1, 1)",
        )
        .bind(self.node)
        .bind(self.secret.as_slice())
        .bind(&self.binding)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE game_node_bootstrap_authorizations SET consumed_node_id = $1, consumed_at = 1
              WHERE launch_binding = $2",
        )
        .bind(self.node)
        .bind(&self.binding)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO game_runtime_scope_assignments
                (scope_key, world_id, channel_id, ownership_generation, state, holder_node_id,
                 holder_registration_revision, source_revision, decision_identity, operation_key, decided_at)
             VALUES (decode('01', 'hex') || uuid_send($1) || uuid_send($2), $1, $2, 1, 1, $3, 1, 1,
                     'host-evidence', decode(repeat('00', 32), 'hex'), 1)",
        )
        .bind(self.world)
        .bind(self.channel)
        .bind(self.node)
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO admin_world_admission (world_id, state, revision) VALUES ($1, 'open', $2)")
            .bind(self.world)
            .bind(admission)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn admission(&self, pool: &sqlx::PgPool, state: &str) -> Result<(), WireError> {
        sqlx::query("UPDATE admin_world_admission SET state = $2, revision = $3 WHERE world_id = $1")
            .bind(self.world)
            .bind(state)
            .bind(Uuid::now_v7())
            .execute(pool)
            .await?;
        Ok(())
    }

    async fn commit(&self, pool: &sqlx::PgPool, operation: &str, result: Value) -> Result<Uuid, WireError> {
        self.commit_at(pool, operation, result, OffsetDateTime::now_utc()).await
    }

    /// Change the state and keep the revision.
    async fn admission_state(&self, pool: &sqlx::PgPool, state: &str) -> Result<(), WireError> {
        sqlx::query("UPDATE admin_world_admission SET state = $2 WHERE world_id = $1")
            .bind(self.world)
            .bind(state)
            .execute(pool)
            .await?;
        Ok(())
    }

    /// One committed node effect with its receipt.
    async fn commit_at(
        &self,
        pool: &sqlx::PgPool,
        operation: &str,
        result: Value,
        completed_at: OffsetDateTime,
    ) -> Result<Uuid, WireError> {
        let (id, request) = (Uuid::now_v7(), Uuid::now_v7());
        let envelope = json!({
            "kind": "command", "operation": operation, "dry_run": false,
            "target": { "world_id": self.world, "node_id": self.node },
        });
        let receipt = json!({
            "completed_at": completed_at.format(&Rfc3339)?,
            "result": { "operation": operation, "result": result },
        });
        let mut tx = seed(pool).await?;
        attempt(&mut tx, id, request, &envelope, Some(&receipt)).await?;
        sqlx::query(
            "INSERT INTO admin_node_receipts (operation_id, request_id, binding, receipt)
             VALUES ($1, $2, 'host-evidence', $3)",
        )
        .bind(id)
        .bind(request)
        .bind(Json(&receipt))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    async fn receipt(&self, pool: &sqlx::PgPool, drain: Uuid, save: Uuid) -> Result<Option<String>, WireError> {
        let mut tx = pool.begin().await?;
        tx.execute("SET LOCAL ROLE oteryn_game_runtime").await?;
        let digest = sqlx::query_scalar("SELECT public.game_admin_issue_host_drain_receipt($1, $2, $3, $4)")
            .bind(self.world)
            .bind(self.channel)
            .bind(drain)
            .bind(save)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(digest)
    }

    async fn authorize_next(&self, pool: &sqlx::PgPool, binding: &str, secret: [u8; 32]) -> Result<(), WireError> {
        sqlx::query(
            "INSERT INTO game_node_bootstrap_authorizations
                (authorization_digest, launch_binding, supersedes_node_id, issued_at)
             VALUES (sha256($1), $2, $3, 0)",
        )
        .bind(secret.as_slice())
        .bind(binding)
        .bind(self.node)
        .execute(pool)
        .await?;
        Ok(())
    }

    async fn delegate(&self, pool: &sqlx::PgPool, id: &str, verb: &str, request: Uuid) -> Result<bool, WireError> {
        let mut tx = pool.begin().await?;
        tx.execute("SET LOCAL ROLE oteryn_game_admin_agent").await?;
        let issued = sqlx::query_scalar(
            "SELECT public.game_admin_issue_host_delegation($1, 'game-test-01', $2, $3, $4, $5, $6)",
        )
        .bind(id)
        .bind(verb)
        .bind(request)
        .bind(AGENT)
        .bind(self.world)
        .bind(self.channel)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(issued)
    }
}

/// Write rows without their writers' triggers and references.
async fn seed(pool: &sqlx::PgPool) -> Result<sqlx::Transaction<'static, sqlx::Postgres>, WireError> {
    let mut tx = pool.begin().await?;
    tx.execute("SET LOCAL session_replication_role = replica").await?;
    Ok(tx)
}

async fn attempt(
    connection: &mut PgConnection,
    operation: Uuid,
    request: Uuid,
    envelope: &Value,
    receipt: Option<&Value>,
) -> Result<(), WireError> {
    sqlx::query(
        "INSERT INTO admin_effect_attempts
            (request_id, operation_id, agent_id, owner_epoch, envelope, state, receipt)
         VALUES ($1, $2, $3, 1, $4, CASE WHEN $5::jsonb IS NULL THEN 'pending' ELSE 'committed' END, $5)",
    )
    .bind(request)
    .bind(operation)
    .bind(AGENT)
    .bind(Json(envelope))
    .bind(receipt.map(Json))
    .execute(connection)
    .await?;
    Ok(())
}

fn drained(sessions: u32) -> Value {
    json!({ "admission_closed": true, "gameplay_sealed": true, "sessions_remaining": sessions })
}

fn saved(revision: Uuid, at: OffsetDateTime) -> Result<Value, WireError> {
    Ok(json!({ "save_receipt_id": revision, "saved_at": at.format(&Rfc3339)? }))
}

#[test]
fn postgres_host_drain_receipt_is_current_only_while_admission_stays_closed() -> Result<(), WireError> {
    run_optional(async |pool| {
        crate::read::database::MIGRATOR.run(pool).await?;
        let launch = Launch::new(pool).await?;
        launch.run_node(pool, Uuid::now_v7()).await?;
        let revision = Uuid::now_v7();
        let now = OffsetDateTime::now_utc;
        let before = now() - Duration::seconds(5);
        let open_drain = launch.commit_at(pool, "node.drain", drained(0), before).await?;
        launch.admission(pool, "closed").await?;
        let early = launch.commit(pool, "world.save_now", saved(revision, now())?).await?;
        let busy = launch.commit(pool, "node.drain", drained(1)).await?;
        let drain = launch.commit(pool, "node.drain", drained(0)).await?;
        let save = launch.commit(pool, "world.save_now", saved(revision, now())?).await?;
        let undated = json!({ "save_receipt_id": revision });
        let undated = launch.commit(pool, "world.save_now", undated).await?;
        let unused = launch.commit(pool, "node.drain", drained(0)).await?;
        let last = launch.commit(pool, "world.save_now", saved(revision, now())?).await?;
        let stale = launch.commit(pool, "world.save_now", saved(revision, before)?).await?;
        let after = now() + Duration::seconds(5);
        let future = launch.commit(pool, "world.save_now", saved(revision, after)?).await?;

        // Only the admission state differs from the receipt that is issued below.
        launch.admission_state(pool, "open").await?;
        assert_eq!(launch.receipt(pool, drain, save).await?, None, "admission is open");
        launch.admission_state(pool, "closed").await?;
        assert_eq!(launch.receipt(pool, open_drain, save).await?, None, "drained before the closing");
        assert_eq!(launch.receipt(pool, drain, undated).await?, None, "no save time");
        assert_eq!(launch.receipt(pool, drain, stale).await?, None, "saved before the drain completed");
        assert_eq!(launch.receipt(pool, drain, future).await?, None, "saved after its receipt completed");
        assert_eq!(launch.receipt(pool, busy, save).await?, None, "sessions remain");
        assert_eq!(launch.receipt(pool, drain, early).await?, None, "saved before the drain");
        assert_eq!(launch.receipt(pool, save, drain).await?, None, "swapped operations");
        let digest = launch.receipt(pool, drain, save).await?.ok_or("no drain receipt")?;
        assert_eq!(launch.receipt(pool, drain, save).await?.as_ref(), Some(&digest));
        assert_eq!(launch.receipt(pool, drain, last).await?, None, "one receipt for each drain");
        let recorded: Vec<String> = sqlx::query_scalar(
            "SELECT receipt_digest FROM admin_host_drain_receipts WHERE world_id = $1",
        )
        .bind(launch.world)
        .fetch_all(pool)
        .await?;
        assert_eq!(recorded, std::slice::from_ref(&digest));

        let other = Launch {
            binding: "host-other".into(),
            secret: [29; 32],
            world: Uuid::now_v7(),
            channel: Uuid::now_v7(),
            node: Uuid::now_v7(),
        };
        seed_launch(pool, &other.binding, &other.secret).await?;
        with_supervisor(pool, other.scope(), async |foreign| {
            assert!(evidence::drained(&launch.target()?, &foreign, &digest).await.is_err());
            assert_eq!(evidence::drained(&other.target()?, &foreign, &digest).await?, None);
            assert_denied(
                sqlx::query("SELECT 1 FROM public.admin_host_drain_receipts").execute(&foreign).await,
            );
            Ok(())
        })
        .await?;
        with_supervisor(pool, launch.scope(), async |supervisor| {
            let target = launch.target()?;
            assert_eq!(
                evidence::drained(&target, &supervisor, &digest).await?,
                Some((launch.node, revision))
            );
            assert_eq!(evidence::drained(&target, &supervisor, &"0".repeat(64)).await?, None);

            let fence = evidence::fence(&target, &supervisor, &digest).await?.ok_or("no fence")?;
            let mut writer = pool.begin().await?;
            writer.execute("SET LOCAL lock_timeout = '200ms'").await?;
            let reopened = sqlx::query("UPDATE admin_world_admission SET state = 'open' WHERE world_id = $1")
                .bind(launch.world)
                .execute(&mut *writer)
                .await;
            assert!(matches!(
                reopened,
                Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("55P03")
            ));
            writer.rollback().await?;
            fence.rollback().await?;

            launch.admission(pool, "open").await?;
            assert_eq!(evidence::drained(&target, &supervisor, &digest).await?, None);
            launch.admission(pool, "closed").await?;
            assert_eq!(evidence::drained(&target, &supervisor, &digest).await?, None);
            assert_eq!(launch.receipt(pool, drain, save).await?, None, "issued before the reopening");
            assert_eq!(launch.receipt(pool, unused, last).await?, None, "drained before the reopening");

            // A revision without a time cannot prove the order.
            sqlx::query("UPDATE admin_world_admission SET revision = $2 WHERE world_id = $1")
                .bind(launch.world)
                .bind(Uuid::nil())
                .execute(pool)
                .await?;
            assert_eq!(launch.receipt(pool, unused, last).await?, None, "untimed admission");
            Ok(())
        })
        .await
    })
}

#[test]
fn postgres_host_relaunch_advances_only_to_the_single_successor() -> Result<(), WireError> {
    run_optional(async |pool| {
        crate::read::database::MIGRATOR.run(pool).await?;
        let launch = Launch::new(pool).await?;
        launch.run_node(pool, Uuid::now_v7()).await?;
        with_supervisor(pool, launch.scope(), async |supervisor| {
            let target = launch.target()?;
            assert_eq!(evidence::successor(&target, &supervisor).await?, None);
            assert!(!evidence::advance(&target, &supervisor, "host-next").await);

            launch.authorize_next(pool, "host-revoked", [31; 32]).await?;
            launch.authorize_next(pool, "host-next", [37; 32]).await?;
            assert_eq!(evidence::successor(&target, &supervisor).await?, None, "two successors");
            sqlx::query(
                "INSERT INTO game_node_bootstrap_authorization_revocations
                    (authorization_digest, revoked_by, revoked_at) VALUES (sha256($1), 'test', 1)",
            )
            .bind([31u8; 32].as_slice())
            .execute(pool)
            .await?;
            assert_eq!(evidence::successor(&target, &supervisor).await?.as_deref(), Some("host-next"));

            for (next, secret, accepted) in [
                ("host-next", [37u8; 32], true),
                ("host-next", [31; 32], false),
                ("host-next", launch.secret, false),
                ("host-revoked", [31; 32], false),
                (launch.binding.as_str(), launch.secret, false),
            ] {
                assert_eq!(
                    evidence::accepts(&target, &supervisor, next, secret).await?,
                    accepted,
                    "{next} {}",
                    secret[0]
                );
            }

            assert!(!evidence::advance(&target, &supervisor, "host-revoked").await);
            assert_eq!(evidence::assigned(&target, &supervisor).await?.as_ref(), Some(&launch.binding));
            assert!(evidence::advance(&target, &supervisor, "host-next").await);
            assert_eq!(evidence::assigned(&target, &supervisor).await?.as_deref(), Some("host-next"));
            // A supervisor that restarts with its installed binding has no authority for the old launch.
            assert!(!evidence::advance(&launch.target()?, &supervisor, "host-next").await);
            Ok(())
        })
        .await
    })
}

#[test]
fn postgres_host_delegation_needs_a_current_approval_and_serves_one_verb() -> Result<(), WireError> {
    run_optional(async |pool| {
        crate::read::database::MIGRATOR.run(pool).await?;
        let launch = Launch::new(pool).await?;
        launch.run_node(pool, Uuid::now_v7()).await?;
        let (operation, request, previewed) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
        let approval = Uuid::now_v7().to_string();
        let now = OffsetDateTime::now_utc();
        let time = now.format(&Rfc3339)?;
        let digest = "a".repeat(64);
        let mut preview = json!({
            "kind": "command", "operation": "world.restart", "operation_version": 1, "dry_run": true,
            "admin_operation_id": Uuid::now_v7(), "risk_class": "R4", "issued_at": time,
            "actor": { "admin_id": "requester", "permission": "world.restart", "step_up_at": time },
            "reason": { "code": "maintenance", "ticket_ref": "ADM-03" },
            "target": { "world_id": launch.world }, "params": {}, "approvals": [],
        });
        let mut parent = preview.clone();
        preview["request_id"] = json!(previewed);
        parent["request_id"] = json!(request);
        parent["dry_run"] = json!(false);
        parent["admin_operation_id"] = json!(operation);
        parent["params"]["preview_digest"] = json!(digest);
        parent["approvals"] = json!([{ "approval_id": approval, "admin_id": "approver", "approved_at": time }]);
        let evidence_row = json!({
            "operation_id": operation, "requester": "requester", "approver": "approver",
            "approved_at": time, "authority_revision": 1, "preview_digest": digest,
        });
        let mut tx = seed(pool).await?;
        attempt(&mut tx, Uuid::now_v7(), previewed, &preview, Some(&json!({}))).await?;
        attempt(&mut tx, operation, request, &parent, None).await?;
        sqlx::query(
            "INSERT INTO admin_effect_previews (preview_digest, intent_digest, preview, request_id, valid_until)
             VALUES ($1, 'intent', '{}', $2, clock_timestamp() + interval '10 minutes')",
        )
        .bind(&digest)
        .bind(previewed)
        .execute(&mut *tx)
        .await?;
        tx.execute("UPDATE admin_effect_authority SET revision = 1, environment = 'test' WHERE singleton")
            .await?;
        tx.commit().await?;

        with_supervisor(pool, launch.scope(), async |supervisor| {
            let target = launch.target()?;
            assert!(!launch.delegate(pool, "delegation-1", "restart", request).await?, "not approved");
            sqlx::query("INSERT INTO admin_effect_approvals (approval_id, evidence, revision) VALUES ($1, $2, 1)")
                .bind(&approval)
                .bind(Json(&evidence_row))
                .execute(pool)
                .await?;
            assert!(!launch.delegate(pool, "delegation-1", "restart", Uuid::now_v7()).await?);
            assert_eq!(evidence::delegated(&target, &supervisor, "delegation-1").await?, None);
            for _ in 0..2 {
                assert!(launch.delegate(pool, "delegation-1", "restart", request).await?);
            }
            assert!(!launch.delegate(pool, "delegation-1", "stop", request).await?, "another verb");
            assert!(!launch.delegate(pool, "delegation-2", "restart", request).await?, "one approval");

            let (binding, expires_at) = evidence::delegated(&target, &supervisor, "delegation-1")
                .await?
                .ok_or("no delegation")?;
            let binding = serde_json::to_value(binding)?;
            assert_eq!(binding["operation"], "world-restart");
            assert_eq!(binding["approved_verb"], "restart");
            assert_eq!(binding["admin_operation_id"], json!(operation));
            assert_eq!(binding["approval_id"], json!(approval));
            assert_eq!(binding["world_id"], json!(launch.world));
            assert_eq!(binding["node_id"], "game-test-01");
            assert_eq!(expires_at, u64::try_from((now + Duration::minutes(30)).unix_timestamp())?);

            sqlx::query("UPDATE admin_effect_approvals SET revoked = true WHERE approval_id = $1")
                .bind(&approval)
                .execute(pool)
                .await?;
            assert_eq!(evidence::delegated(&target, &supervisor, "delegation-1").await?, None);
            assert!(!launch.delegate(pool, "delegation-1", "restart", request).await?, "revoked");
            assert_denied(
                sqlx::query("SELECT 1 FROM public.admin_host_delegations").execute(&supervisor).await,
            );
            Ok(())
        })
        .await
    })
}
