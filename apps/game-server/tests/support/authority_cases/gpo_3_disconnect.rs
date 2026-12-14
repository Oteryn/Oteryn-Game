use crate::bestiary_postgres_harness::{
    CHANNEL, Harness, TestResult, WORLD, configured_admin, id, runtime,
};
use oteryn_admin_contracts::{
    CharacterDisconnectResult, ErrorCode as E, NodeAdminReply as Reply, NodeAdminRequest,
    NodeResult, Request,
};
use production_server::{
    foundation::{ChannelId, WorldId},
    node::execute_character_session_disconnect,
};
use serde_json::json;

const PREVIEW: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-3/preview.request.json"
);

type DisconnectCase =
    for<'h> fn(&'h Harness) -> std::pin::Pin<Box<dyn Future<Output = TestResult> + 'h>>;

fn run_pg(name: &'static str, case: DisconnectCase) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime().map_err(|e| e.to_string())?.block_on(async {
                let h = Harness::create(admin, name, false)
                    .await
                    .map_err(|e| e.to_string())?;
                let result = case(&h).await.map_err(|e| e.to_string());
                h.cleanup().await.map_err(|e| e.to_string())?;
                result
            })
        })?
        .join()
        .map_err(|_| "disconnect PG case panicked")??;
    Ok(())
}

async fn request(h: &Harness) -> TestResult<Request> {
    let mut r: Request = serde_json::from_str(PREVIEW)?;
    (r.actor.step_up_at, r.issued_at, r.expires_at) = sqlx::query_as(
        r#"SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                  to_char(clock_timestamp() AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                  to_char((clock_timestamp() + interval '1 minute') AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
    ).fetch_one(&h.pool).await?;
    Ok(r)
}

async fn decide(h: &Harness, request: Request) -> TestResult<Reply> {
    use std::time::Duration;
    use tokio::time::Instant;

    let world = WorldId::decode(&id(WORLD)).map_err(crate::bestiary_postgres_harness::debug)?;
    let channel =
        ChannelId::decode(&id(CHANNEL)).map_err(crate::bestiary_postgres_harness::debug)?;
    let input = NodeAdminRequest {
        agent_id: "test-agent".into(),
        request,
    };
    let deadline = Instant::now() + production_server::durability::ROOT_RECOVERY_WINDOW;
    loop {
        let reply = execute_character_session_disconnect(
            &h.root,
            world,
            channel,
            h.node.fact(),
            1,
            input.clone(),
        )
        .await;
        let now = Instant::now();
        if !matches!(reply, Reply::NotIssued { code: E::AdmBusy }) || now >= deadline {
            return Ok(reply);
        }
        // PgPool returns the previous holder asynchronously. Retry only a
        // confirmed pre-issuance busy reply, preserving every other outcome.
        h.root
            .wait_holder_retry(now, (now + Duration::from_millis(10)).min(deadline))
            .await;
    }
}

async fn grant(h: &Harness, r: &Request) -> TestResult {
    sqlx::query("INSERT INTO game_admin_disconnect_grants VALUES($1,$2::text::uuid,($3->>'channel_id')::uuid)")
        .bind(&r.actor.admin_id).bind(&r.target.world_id).bind(sqlx::types::Json(&r.params))
        .execute(&h.pool).await?;
    Ok(())
}

fn execution(preview: &Request, digest: String) -> Request {
    let mut r = preview.clone();
    r.admin_operation_id = "019a5620-0000-7000-8000-000000000003".into();
    r.request_id = "019a5620-0000-7000-8000-000000000004".into();
    r.dry_run = false;
    r.params["preview_digest"] = json!(digest);
    r
}

async fn preview(h: &Harness, r: &Request) -> TestResult<oteryn_admin_contracts::Preview> {
    match decide(h, r.clone()).await? {
        Reply::CharacterDisconnectPreview { preview } => Ok(preview),
        other => Err(format!("expected dry-run preview, got {other:?}").into()),
    }
}

// Exercise the constraint trigger in the same transaction shape as the
// native release owner, including its subsequent claims and proof cleanup.
async fn terminal_owner_writes(h: &Harness, commit: bool) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "UPDATE game_durability_reconnect_sessions
                  SET session_state=3,current_transport_ref=NULL,prepared_attempt_ref=NULL",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE game_durability_admission_character_guards SET holder_game_session_id=NULL",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE game_durability_admission_account_guards
                    SET holder_game_session_id=NULL,presence_character_id=NULL",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query("SET CONSTRAINTS game_admin_disconnect_finish IMMEDIATE")
        .execute(&mut *tx)
        .await?;
    if commit {
        tx.commit().await?;
    } else {
        tx.rollback().await?;
    }
    Ok(())
}

async fn subsequent_login(h: &Harness) -> TestResult {
    const NEXT: &str = "019a5620-0000-7000-8000-000000000095";
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "INSERT INTO game_durability_reconnect_sessions (
             game_session_id, account_id, character_id, world_id, runtime_scope_kind,
             runtime_scope_world_id, runtime_scope_channel_id, control_loss_epoch, original_grace_deadline,
             predecessor_generation, character_lease_generation, scope_ownership_generation,
             current_generation, current_transport_ref, session_state
         )
         SELECT $1::text::uuid, account_id, character_id, world_id, runtime_scope_kind,
                runtime_scope_world_id, runtime_scope_channel_id, control_loss_epoch, original_grace_deadline,
                predecessor_generation, character_lease_generation + 1, scope_ownership_generation,
                1, decode(repeat('56',16),'hex'), 2
           FROM game_durability_reconnect_sessions WHERE session_state = 3",
    ).bind(NEXT).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_durability_admission_character_guards
                  SET holder_game_session_id = $1::text::uuid, lease_generation = lease_generation + 1")
        .bind(NEXT).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_durability_admission_account_guards a
                    SET holder_game_session_id = $1::text::uuid, presence_character_id = s.character_id
                   FROM game_durability_reconnect_sessions s WHERE s.game_session_id = $1::text::uuid")
        .bind(NEXT).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

#[test]
fn disconnect_live_fence_and_terminal_receipt_survive_lost_reply() -> TestResult {
    run_pg("gpo3_live", |h| {
        Box::pin(async move {
            let dry_run = request(h).await?;
            grant(h, &dry_run).await?;
            sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=2,
                 reconnect_proof_hash=decode(repeat('12',32),'hex'), reconnect_proof_generation=1,
                 reconnect_proof_expires_at=2000000000, reconnect_proof_channel_id=runtime_scope_channel_id")
            .execute(&h.pool).await?;
            let preview = preview(h, &dry_run).await?;
            assert_eq!(preview.effects.len(), 1);
            assert_eq!(h.count("game_admin_disconnect_pending").await?, 0);
            let execute = execution(&dry_run, preview.digest);
            assert!(matches!(
                decide(h, execute.clone()).await?,
                Reply::CharacterDisconnectPending
            ));
            assert_eq!(h.count("game_admin_disconnect_pending").await?, 1);
            assert_eq!(h.count("admin_node_receipts").await?, 0);
            let proofs_fenced: bool = sqlx::query_scalar(
                "SELECT security_revoked AND reconnect_proof_hash IS NULL
               FROM game_durability_reconnect_sessions",
            )
            .fetch_one(&h.pool)
            .await?;
            assert!(proofs_fenced);
            let rotate = sqlx::query("UPDATE game_durability_reconnect_sessions
           SET reconnect_proof_hash=decode(repeat('34',32),'hex'), reconnect_proof_generation=1,
               reconnect_proof_expires_at=2000000000, reconnect_proof_channel_id=runtime_scope_channel_id")
            .execute(&h.pool).await;
            assert_eq!(
                rotate
                    .err()
                    .and_then(|e| e.as_database_error()?.code().map(|v| v.into_owned()))
                    .as_deref(),
                Some("23514")
            );
            assert!(
                sqlx::query("UPDATE game_durability_reconnect_sessions SET current_generation=2")
                    .execute(&h.pool)
                    .await
                    .is_err()
            );
            assert!(matches!(
                decide(h, execute.clone()).await?,
                Reply::CharacterDisconnectPending
            ));

            terminal_owner_writes(h, false).await?;
            assert_eq!(h.count("admin_node_receipts").await?, 0);
            terminal_owner_writes(h, true).await?;
            assert_eq!(h.count("game_admin_disconnect_pending").await?, 0);
            let Reply::Completed { receipt } = decide(h, execute.clone()).await? else {
                return Err(
                    "terminal release did not produce the retained disconnect receipt".into(),
                );
            };
            assert!(
                matches!(&receipt.result, NodeResult::CharacterSessionDisconnect(CharacterDisconnectResult::Ended { end_event_ref, .. }) if end_event_ref.as_str() == receipt.ledger_id)
            );
            subsequent_login(h).await?;
            let Reply::Completed { receipt: replay } = decide(h, execute.clone()).await? else {
                return Err("exact replay did not recover the terminal receipt".into());
            };
            assert_eq!(
                serde_json::to_value(receipt)?,
                serde_json::to_value(replay)?
            );
            let new_session_preserved: bool = sqlx::query_scalar(
                "SELECT NOT security_revoked AND current_transport_ref IS NOT NULL
                   FROM game_durability_reconnect_sessions WHERE session_state = 2",
            )
            .fetch_one(&h.pool)
            .await?;
            assert!(new_session_preserved);
            let mut conflicting = execute;
            conflicting
                .reason
                .as_mut()
                .ok_or("missing case")?
                .ticket_ref = Some("CASE-OTHER".into());
            assert!(matches!(
                decide(h, conflicting).await?,
                Reply::NotIssued {
                    code: E::AdmIdempotencyConflict
                }
            ));
            assert_eq!(h.count("admin_command_ledger").await?, 1);
            Ok(())
        })
    })
}

#[test]
fn disconnect_offline_preview_records_a_noop_and_rechecks_permission_and_window() -> TestResult {
    run_pg("gpo3_offline", |h| {
        Box::pin(async move {
            let mut r = request(h).await?;
            assert!(matches!(
                decide(h, r.clone()).await?,
                Reply::NotIssued {
                    code: E::AdmForbidden
                }
            ));
            grant(h, &r).await?;
            terminal_owner_writes(h, true).await?;
            let p = preview(h, &r).await?;
            assert!(p.effects.is_empty());
            let execute = execution(&r, p.digest);
            sqlx::query("DELETE FROM game_admin_disconnect_grants")
                .execute(&h.pool)
                .await?;
            assert!(matches!(
                decide(h, execute.clone()).await?,
                Reply::NotIssued {
                    code: E::AdmForbidden
                }
            ));
            grant(h, &r).await?;
            let mut expired = execute.clone();
            expired.expires_at = "2000-01-01T00:00:00Z".into();
            assert!(matches!(
                decide(h, expired).await?,
                Reply::NotIssued {
                    code: E::AdmExpired
                }
            ));
            let Reply::Completed { receipt } = decide(h, execute).await? else {
                return Err("offline authority did not produce the durable no-op".into());
            };
            assert!(matches!(
                receipt.result,
                NodeResult::CharacterSessionDisconnect(
                    CharacterDisconnectResult::AlreadyOffline { .. }
                )
            ));
            assert_eq!(h.count("admin_node_receipts").await?, 1);
            assert_eq!(h.count("game_admin_disconnect_pending").await?, 0);
            r.params["channel_id"] = json!("019a5620-0000-7000-8000-000000000091");
            assert!(matches!(
                decide(h, r).await?,
                Reply::NotIssued {
                    code: E::SessionOwnerSuperseded
                }
            ));
            Ok(())
        })
    })
}

#[test]
fn disconnect_rejects_stale_preview_after_session_generation_changes() -> TestResult {
    run_pg("gpo3_stale", |h| {
        Box::pin(async move {
            let r = request(h).await?;
            grant(h, &r).await?;
            sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=2")
                .execute(&h.pool)
                .await?;
            let p = preview(h, &r).await?;
            let mut reused_preview = r.clone();
            reused_preview
                .reason
                .as_mut()
                .ok_or("missing case")?
                .ticket_ref = Some("CASE-OTHER".into());
            assert!(matches!(
                decide(h, reused_preview).await?,
                Reply::NotIssued {
                    code: E::AdmIdempotencyConflict
                }
            ));
            sqlx::query("UPDATE game_durability_reconnect_sessions SET current_generation=2")
                .execute(&h.pool)
                .await?;
            let replay = preview(h, &r).await?;
            assert_eq!(serde_json::to_value(&p)?, serde_json::to_value(replay)?);
            let execute = execution(&r, p.digest);
            assert!(matches!(
                decide(h, execute).await?,
                Reply::NotIssued {
                    code: E::AdmPreviewStale
                }
            ));
            let mut new_preview = r;
            new_preview.admin_operation_id = "019a5620-0000-7000-8000-000000000097".into();
            new_preview.request_id = "019a5620-0000-7000-8000-000000000098".into();
            assert!(matches!(
                decide(h, new_preview).await?,
                Reply::NotIssued {
                    code: E::SessionGenerationMismatch
                }
            ));
            assert_eq!(h.count("admin_node_receipts").await?, 0);
            assert_eq!(h.count("game_admin_disconnect_pending").await?, 0);
            Ok(())
        })
    })
}
