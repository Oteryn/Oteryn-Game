use crate::bestiary_postgres_harness::{Harness, TestResult, configured_admin, debug, runtime};

fn operator_cannot_execute(signature: &'static str) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime().map_err(debug)?.block_on(async {
                let harness = Harness::create_with_admission_seed(admin, "offline_executor", false, false).await?;
                let (legacy, runtime, control, public, executor): (bool, bool, bool, bool, bool) =
                    sqlx::query_as(
                        "SELECT has_function_privilege('oteryn_game_offline_admin',p.oid,'EXECUTE'),
                                has_function_privilege('oteryn_game_runtime',p.oid,'EXECUTE'),
                                has_function_privilege('oteryn_game_control',p.oid,'EXECUTE'),
                                EXISTS (
                                  SELECT FROM aclexplode(COALESCE(p.proacl,acldefault('f',p.proowner))) a
                                  WHERE a.grantee=0 AND a.privilege_type='EXECUTE'
                                ),
                                COALESCE(has_function_privilege(
                                  to_regrole('oteryn_game_offline_executor')::oid,p.oid,'EXECUTE'),false)
                         FROM pg_proc p WHERE p.oid=$1::text::regprocedure",
                    )
                    .bind(signature)
                    .fetch_one(&harness.pool)
                    .await?;
                harness.cleanup().await?;
                assert!(!legacy, "operator has EXECUTE on {signature}");
                assert!(!runtime && !control && !public, "unexpected EXECUTE on {signature}");
                assert!(executor, "executor must have EXECUTE on {signature}");
                eprintln!("OFFLINE_EXECUTOR_ACL PG EXECUTED {signature}");
                Ok::<(), Box<dyn std::error::Error>>(())
            }).map_err(debug)
        })?
        .join()
        .map_err(|_| "offline executor PostgreSQL worker failed")??;
    Ok(())
}

#[test]
fn operator_cannot_execute_status() -> TestResult {
    operator_cannot_execute("game_admin_offline_status(bytea)")
}

#[test]
fn operator_cannot_execute_maintenance() -> TestResult {
    operator_cannot_execute("game_admin_offline_maintenance(bytea)")
}

#[test]
fn operator_cannot_execute_prepare_logout() -> TestResult {
    operator_cannot_execute("game_admin_offline_prepare_logout(bytea)")
}

#[test]
fn operator_cannot_execute_terminal() -> TestResult {
    operator_cannot_execute("game_admin_offline_terminal(bytea,bigint,text)")
}

#[test]
fn operator_cannot_execute_prepare_relocation() -> TestResult {
    operator_cannot_execute("game_admin_offline_prepare_relocation(bytea)")
}

#[test]
fn operator_cannot_execute_relocate() -> TestResult {
    operator_cannot_execute("game_admin_offline_relocate(uuid,uuid,uuid,numeric,numeric,numeric,bytea,uuid,bigint,bytea)")
}

#[test]
fn operator_cannot_execute_sanction() -> TestResult {
    operator_cannot_execute("game_admin_offline_sanction(bytea,bytea)")
}

pub(super) async fn bind_actor(
    harness: &Harness,
    login: &str,
    deployment: &str,
    actor: &str,
) -> TestResult {
    sqlx::query(
        "INSERT INTO game_admin_offline_executor_actors (executor_login, deployment, actor)
         SELECT oid, $2, $3::name FROM pg_roles WHERE rolname = $1",
    )
    .bind(login)
    .bind(deployment)
    .bind(actor)
    .execute(&harness.pool)
    .await?;
    Ok(())
}

pub(super) async fn begin_sql_fixture(
    connection: &mut sqlx::PgConnection,
) -> Result<sqlx::PgTransaction<'_>, sqlx::Error> {
    use sqlx::Connection;
    sqlx::query("SET transaction_timeout = '1s'")
        .execute(&mut *connection)
        .await?;
    let mut tx = connection
        .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
        .await?;
    sqlx::query("SELECT public.game_admin_offline_lock_executor_slot()")
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

use crate::bestiary_postgres_harness::{WORLD, id};
use crate::durability::DurabilityRoot;
use crate::node::{
    offline_admin::{Committed, Failure, OfflineWorldExecutor, Refusal, WorldAction, WorldRequest},
    uuid_text,
};
use sqlx::{Connection, PgConnection};
use std::{future::pending, time::Duration};

async fn submit_status(
    executor: &OfflineWorldExecutor,
    request: &WorldRequest,
) -> Result<Committed, Failure> {
    executor.execute(request, None, pending()).await
}

struct ExecutorFixture<'a> {
    harness: &'a Harness,
    url: String,
    request: WorldRequest,
}

impl ExecutorFixture<'_> {
    fn executor(&self) -> TestResult<OfflineWorldExecutor> {
        Ok(OfflineWorldExecutor::new(DurabilityRoot::connect_test_runtime(&self.url)?))
    }

    async fn audit_count(&self) -> TestResult<i64> {
        self.harness.count("admin_command_ledger").await
    }

    async fn wait_on_audit(&self) -> TestResult {
        self.wait_for_blocked_query("SELECT game_admin_offline_status%", true).await
    }

    async fn wait_for_blocked_query(&self, query: &str, expected: bool) -> TestResult {
        tokio::time::timeout(Duration::from_millis(750), async {
            loop {
                let waiting: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT FROM pg_stat_activity
                     WHERE datname=current_database() AND wait_event_type='Lock'
                       AND query LIKE $1)",
                )
                .bind(query)
                .fetch_one(&self.harness.pool)
                .await?;
                if waiting == expected {
                    return Ok::<(), sqlx::Error>(());
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }).await??;
        Ok(())
    }

    async fn hold_world(&self) -> TestResult {
        use crate::bestiary_postgres_harness::{register, scope};
        use crate::durability::runtime_scope_assignment::{
            AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
        };
        let h = self.harness;
        let next = register(&h.root, 2).await?;
        let scope = scope()?;
        let predecessor = h.root.read_runtime_scope_predecessor(scope).await
            .map_err(debug)?.ok_or("test World assignment")?;
        let assignment = h.writer.submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([9; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Replace { scope, predecessor, target: next.fact() },
        }).await.map_err(debug)?;
        assert!(matches!(assignment, AssignmentOutcome::Committed(_)));
        Ok(())
    }

    async fn pause_commit(&self) -> TestResult<sqlx::PgTransaction<'_>> {
        sqlx::raw_sql(
            "CREATE TABLE executor_commit_fixture (value integer);
             GRANT SELECT ON executor_commit_fixture TO PUBLIC;
             CREATE FUNCTION pause_executor_commit() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN PERFORM FROM executor_commit_fixture; RETURN NULL; END; $$;
             CREATE CONSTRAINT TRIGGER pause_executor_commit AFTER INSERT ON admin_command_ledger
             DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION pause_executor_commit();",
        ).execute(&self.harness.pool).await?;
        let mut blocker = self.harness.pool.begin().await?;
        sqlx::query("LOCK TABLE executor_commit_fixture IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *blocker).await?;
        Ok(blocker)
    }
}

fn executor_case(
    name: &'static str,
    exercise: impl AsyncFn(&ExecutorFixture<'_>) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime().map_err(debug)?.block_on(async {
                let h = Harness::create_with_admission_seed(admin.clone(), "exec", false, false).await?;
                let salt = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos();
                let login = format!("offline_exec_{salt}");
                let result = async {
                    let address = h.database.url.split_once('@').ok_or("fixture address")?.1;
                    let password = format!("{login}_test");
                    let register = sqlx::query_scalar::<_, String>(
                        "SELECT format('CREATE ROLE %I LOGIN PASSWORD %L IN ROLE oteryn_game_offline_executor',
                                       $1::text, $2::text)",
                    )
                    .bind(&login)
                    .bind(&password)
                    .fetch_one(&h.pool).await?;
                    sqlx::query(sqlx::AssertSqlSafe(register)).execute(&h.pool).await?;
                    let grant: String = sqlx::query_scalar(
                        "SELECT format('GRANT CONNECT ON DATABASE %I TO %I', current_database(), $1::text)",
                    )
                    .bind(&login)
                    .fetch_one(&h.pool)
                    .await?;
                    sqlx::query(sqlx::AssertSqlSafe(grant)).execute(&h.pool).await?;
                    let deployment = format!("test:{}", uuid_text(&id(94)));
                    let label: String = sqlx::query_scalar(
                        "SELECT format('ALTER DATABASE %I SET oteryn.offline_deployment = %L',
                                       current_database(), $1::text)",
                    ).bind(&deployment).fetch_one(&h.pool).await?;
                    sqlx::query(sqlx::AssertSqlSafe(label)).execute(&h.pool).await?;
                    let actor = "legacy-actor";
                    bind_actor(&h, &login, &deployment, actor).await?;
                    h.root.revoke_node_registration(h.node.fact()).await.map_err(debug)?;
                    exercise(&ExecutorFixture {
                        harness: &h,
                        url: format!("postgresql://{login}:{password}@{address}"),
                        request: WorldRequest {
                            version: 1,
                            operation_id: uuid_text(&id(93)),
                            world_id: uuid_text(&id(WORLD)),
                            deployment,
                            operator: actor.into(),
                            reason: "offline worker qualification".into(),
                            action: WorldAction::Status,
                        },
                    }).await
                }.await;
                h.cleanup().await?;
                let mut connection = PgConnection::connect(&admin).await?;
                sqlx::query(sqlx::AssertSqlSafe(format!("DROP ROLE IF EXISTS {login}")))
                    .execute(&mut connection).await?;
                result?;
                eprintln!("OFFLINE_EXECUTOR PG EXECUTED {name}");
                Ok::<(), Box<dyn std::error::Error>>(())
            }).map_err(debug)
        })?
        .join().map_err(|_| "offline executor PostgreSQL case panicked")??;
    Ok(())
}

#[test]
fn executor_refuses_unbound_request() -> TestResult {
    executor_case("executor_refuses_unbound_request", async |fixture| {
        let executor = fixture.executor()?;
        let mut request = fixture.request.clone();
        request.operator = "foreign-actor".into();
        assert!(matches!(submit_status(&executor, &request).await,
            Err(Failure::NotIssued(Refusal::Forbidden))));
        assert_eq!(fixture.audit_count().await?, 0);
        assert!(matches!(submit_status(&executor, &fixture.request).await, Ok(Committed::Status(_))));
        Ok(())
    })
}

#[test]
fn executor_overlap_is_busy() -> TestResult {
    executor_case("executor_overlap_is_busy", async |fixture| {
        let mut predecessor = PgConnection::connect(&fixture.url).await?;
        let slot = begin_sql_fixture(&mut predecessor).await?;
        let executor = fixture.executor()?;
        assert!(matches!(submit_status(&executor, &fixture.request).await,
            Err(Failure::NotIssued(Refusal::Busy))));
        assert_eq!(fixture.audit_count().await?, 0);
        slot.rollback().await?;
        assert!(matches!(submit_status(&executor, &fixture.request).await, Ok(Committed::Status(_))));
        Ok(())
    })
}

#[test]
fn executor_precommit_eof_rolls_back() -> TestResult {
    executor_case("executor_precommit_eof_rolls_back", async |fixture| {
        let mut blocker = fixture.harness.pool.begin().await?;
        sqlx::query("LOCK TABLE admin_command_ledger IN SHARE MODE")
            .execute(&mut *blocker).await?;
        let executor = fixture.executor()?;
        let (stop, closed) = tokio::sync::oneshot::channel::<()>();
        let abandoned = executor.execute(&fixture.request, None, async {
            let _ = closed.await;
        });
        let cancel = async {
            fixture.wait_on_audit().await?;
            stop.send(()).map_err(|_| "executor completed before EOF")?;
            blocker.rollback().await?;
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (result, cancel) = tokio::join!(abandoned, cancel);
        cancel?;
        assert!(matches!(result, Err(Failure::ReadFailed)));
        assert_eq!(fixture.audit_count().await?, 0);
        assert!(matches!(submit_status(&executor, &fixture.request).await, Ok(Committed::Status(_))));
        Ok(())
    })
}

#[test]
fn executor_abort_releases_before_retry() -> TestResult {
    executor_case("executor_abort_releases_before_retry", async |fixture| {
        let mut blocker = fixture.harness.pool.begin().await?;
        sqlx::query("LOCK TABLE admin_command_ledger IN SHARE MODE")
            .execute(&mut *blocker)
            .await?;
        let executor = fixture.executor()?;
        let (result, observed) = tokio::join!(
            submit_status(&executor, &fixture.request),
            fixture.wait_on_audit(),
        );
        observed?;
        assert!(matches!(result, Err(Failure::NotIssued(Refusal::PreparationTimedOut))));
        blocker.rollback().await?;
        assert_eq!(fixture.audit_count().await?, 0);
        assert!(matches!(submit_status(&executor, &fixture.request).await, Ok(Committed::Status(_))));
        Ok(())
    })
}

#[test]
fn executor_replays_legacy_receipt() -> TestResult {
    executor_case("executor_replays_legacy_receipt", async |fixture| {
        let request = &fixture.request;
        let canonical = oteryn_admin_contracts::canonical(request).map_err(debug)?;
        let effects = serde_json::json!([{
            "world_admission_observed": {
                "operation_id": request.operation_id, "world_id": request.world_id,
                "state": "open", "revision": null, "observed_at": "2026-12-07T20:00:00Z"
            }
        }]);
        sqlx::query(
            "INSERT INTO admin_command_ledger (
               ledger_id,request_id,admin_operation_id,operation,operation_version,params_digest,
               canonical_request,signer_key_id,admin_id,risk_class,target,status,effects,
               started_at,finished_at,agent_id
             ) VALUES ($1::text::uuid,$1::text::uuid,$1::text::uuid,'offline.world.status',1,
               rtrim(translate(encode(sha256($2),'base64'),'+/','-_'),'='),
               $2,'oteryn-game-ops',$3,'R0',
               jsonb_build_object('world_id',$4::text,'node_id',NULL,'character_id',NULL,'account_ref',NULL),
               'succeeded',$5,transaction_timestamp(),clock_timestamp(),'oteryn-game-ops')",
        )
        .bind(&request.operation_id)
        .bind(&canonical)
        .bind(&request.operator)
        .bind(&request.world_id)
        .bind(&effects)
        .execute(&fixture.harness.pool)
        .await?;
        let executor = fixture.executor()?;
        let Committed::Status(replayed) = submit_status(&executor, request).await.map_err(debug)? else {
            return Err("expected retained status".into());
        };
        assert_eq!(replayed.observed_at, "2026-12-07T20:00:00Z");
        assert_eq!(fixture.audit_count().await?, 1);
        Ok(())
    })
}

#[test]
fn executor_refuses_conflicting_replay() -> TestResult {
    executor_case("executor_refuses_conflicting_replay", async |fixture| {
        let executor = fixture.executor()?;
        assert!(matches!(submit_status(&executor, &fixture.request).await, Ok(Committed::Status(_))));
        let mut conflicting = fixture.request.clone();
        conflicting.reason.push_str(" different");
        assert!(matches!(submit_status(&executor, &conflicting).await,
            Err(Failure::NotIssued(Refusal::OperationConflict))));
        assert_eq!(fixture.audit_count().await?, 1);
        Ok(())
    })
}

#[test]
fn executor_restart_recovers_receipt_in_held_world() -> TestResult {
    executor_case("executor_restart_recovers_receipt_in_held_world", async |fixture| {
        let executor = fixture.executor()?;
        let Committed::Status(first) = submit_status(&executor, &fixture.request).await.map_err(debug)? else {
            return Err("expected status".into());
        };
        drop(executor);

        fixture.hold_world().await?;
        let restarted = fixture.executor()?;
        let mut fresh = fixture.request.clone();
        fresh.operation_id = uuid_text(&id(95));
        assert!(matches!(submit_status(&restarted, &fresh).await,
            Err(Failure::NotIssued(Refusal::HeldWorld))));
        let Committed::Status(replayed) = submit_status(&restarted, &fixture.request).await.map_err(debug)? else {
            return Err("expected retained status".into());
        };
        assert_eq!(first.observed_at, replayed.observed_at);
        assert_eq!(fixture.audit_count().await?, 1);
        Ok(())
    })
}

#[test]
fn executor_confirmed_abort_is_retryable() -> TestResult {
    executor_case("executor_confirmed_abort_is_retryable", async |fixture| {
        sqlx::raw_sql(
            "CREATE FUNCTION reject_executor_commit() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN RAISE EXCEPTION 'fixture rollback' USING ERRCODE='23514'; END; $$;
             CREATE CONSTRAINT TRIGGER reject_executor_commit AFTER INSERT ON admin_command_ledger
             DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION reject_executor_commit();",
        ).execute(&fixture.harness.pool).await?;
        let executor = fixture.executor()?;
        assert!(matches!(submit_status(&executor, &fixture.request).await,
            Err(Failure::NotIssued(Refusal::WriteFailed))));
        assert_eq!(fixture.audit_count().await?, 0);
        sqlx::query("DROP TRIGGER reject_executor_commit ON admin_command_ledger")
            .execute(&fixture.harness.pool).await?;
        assert!(matches!(submit_status(&executor, &fixture.request).await, Ok(Committed::Status(_))));
        Ok(())
    })
}

#[test]
fn executor_commit_uncertainty_reconciles() -> TestResult {
    executor_case("executor_commit_uncertainty_reconciles", async |fixture| {
        let blocker = fixture.pause_commit().await?;
        let executor = fixture.executor()?;
        let (outcome, observed) = tokio::join!(
            submit_status(&executor, &fixture.request),
            fixture.wait_for_blocked_query("COMMIT", true),
        );
        observed?;
        assert!(matches!(outcome, Err(Failure::IssuedUnknown)));
        fixture.wait_for_blocked_query("COMMIT", false).await?;
        blocker.rollback().await?;
        assert_eq!(fixture.audit_count().await?, 0);
        let recovered = fixture.executor()?;
        assert!(matches!(submit_status(&recovered, &fixture.request).await, Ok(Committed::Status(_))));
        assert_eq!(fixture.audit_count().await?, 1);
        Ok(())
    })
}

#[test]
fn executor_eof_after_commit_send_keeps_the_decision() -> TestResult {
    executor_case("executor_eof_after_commit_send_keeps_the_decision", async |fixture| {
        let blocker = fixture.pause_commit().await?;
        let executor = fixture.executor()?;
        let (stop, closed) = tokio::sync::oneshot::channel::<()>();
        let deciding = executor.execute(&fixture.request, None, async {
            let _ = closed.await;
        });
        let close_peer = async {
            fixture.wait_for_blocked_query("COMMIT", true).await?;
            stop.send(()).map_err(|_| "executor completed before simulated EOF")?;
            blocker.rollback().await?;
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (outcome, closed) = tokio::join!(deciding, close_peer);
        closed?;
        let Committed::Status(committed) = outcome.map_err(debug)? else {
            return Err("expected committed status after EOF".into());
        };
        drop(executor);
        let restarted = fixture.executor()?;
        let Committed::Status(replayed) = submit_status(&restarted, &fixture.request).await.map_err(debug)? else {
            return Err("expected retained status after EOF".into());
        };
        assert_eq!(committed.observed_at, replayed.observed_at);
        assert_eq!(fixture.audit_count().await?, 1);
        Ok(())
    })
}

#[test]
fn executor_partial_request_eof_is_idle() -> TestResult {
    use crate::node::offline_admin::socket::{Incoming, receive};
    use tokio::io::AsyncWriteExt;

    executor_case("executor_partial_request_eof_is_idle", async |fixture| {
        let (mut client, mut worker) = tokio::net::UnixStream::pair()?;
        let uid = crate::node::secure_file::effective_uid();
        client.write_u32(128).await?;
        client.write_all(b"{").await?;
        drop(client);
        assert!(matches!(
            receive(&mut worker, uid, Some(&fixture.request.deployment)).await?,
            Incoming::Idle
        ));
        assert_eq!(fixture.audit_count().await?, 0);
        Ok(())
    })
}

#[test]
fn executor_incomplete_reply_hits_frame_deadline() -> TestResult {
    use crate::node::offline_admin::socket::{FRAME_TIMEOUT, REPLY_BYTES, read_frame};
    use tokio::io::AsyncWriteExt;

    executor_case("executor_incomplete_reply_hits_frame_deadline", async |fixture| {
        let (mut client, mut worker) = tokio::net::UnixStream::pair()?;
        worker.write_u32(128).await?;
        worker.write_all(b"{").await?;
        let outcome = tokio::time::timeout(
            FRAME_TIMEOUT + Duration::from_secs(2),
            read_frame(&mut client, REPLY_BYTES),
        )
        .await
        .map_err(|_| "offline reply exceeded its frame deadline")?;
        assert!(matches!(outcome, Err(error) if error.kind() == std::io::ErrorKind::TimedOut));
        assert_eq!(fixture.audit_count().await?, 0);
        Ok(())
    })
}

#[test]
fn executor_socket_refuses_malformed_or_foreign_requests() -> TestResult {
    use crate::node::offline_admin::socket::{Incoming, receive, write_frame};

    executor_case("executor_socket_refuses_malformed_or_foreign_requests", async |fixture| {
        let uid = crate::node::secure_file::effective_uid();
        let canonical = serde_json::to_vec(&fixture.request)?;
        for (bytes, deployment, reason) in [
            (&b"null"[..], Some(fixture.request.deployment.as_str()), Refusal::InvalidRequest),
            (canonical.as_slice(), Some("test:wrong"), Refusal::Forbidden),
        ] {
            let (mut client, mut worker) = tokio::net::UnixStream::pair()?;
            write_frame(&mut client, bytes).await?;
            assert!(matches!(
                receive(&mut worker, uid, deployment).await?,
                Incoming::Refused(received) if received == reason
            ));
        }
        let (_client, mut worker) = tokio::net::UnixStream::pair()?;
        let rejected = receive(&mut worker, uid.wrapping_add(1), Some(&fixture.request.deployment)).await;
        assert!(matches!(rejected, Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied));
        assert_eq!(fixture.audit_count().await?, 0);
        Ok(())
    })
}

#[test]
fn executor_arms_deadline_before_begin() -> TestResult {
    executor_case("executor_arms_deadline_before_begin", async |fixture| {
        // Stall authorization before the transaction can acquire the deciding slot.
        let mut blocker = fixture.harness.pool.begin().await?;
        sqlx::query("LOCK TABLE game_admin_offline_executor_actors IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *blocker)
            .await?;
        let executor = fixture.executor()?;
        let (result, observed) = tokio::join!(
            submit_status(&executor, &fixture.request),
            fixture.wait_for_blocked_query("SELECT public.game_admin_offline_request%", true),
        );
        observed?;
        assert!(matches!(result, Err(Failure::NotIssued(Refusal::PreparationTimedOut))));
        blocker.rollback().await?;
        assert_eq!(fixture.audit_count().await?, 0);
        assert!(matches!(submit_status(&executor, &fixture.request).await, Ok(Committed::Status(_))));
        Ok(())
    })
}

#[test]
fn executor_owns_commit_after_prepare() -> TestResult {
    executor_case("executor_owns_commit_after_prepare", async |fixture| {
        let mut direct = PgConnection::connect(&fixture.url).await?;
        sqlx::query("SET transaction_timeout = '1s'")
            .execute(&mut direct).await?;
        let error = sqlx::query("SELECT game_admin_offline_status($1)")
            .bind(oteryn_admin_contracts::canonical(&fixture.request).map_err(debug)?)
            .execute(&mut direct).await
            .err().ok_or("checked writer accepted an unowned transaction")?;
        assert_eq!(error.as_database_error().and_then(|error| error.code()).as_deref(), Some("42501"));
        assert_eq!(fixture.audit_count().await?, 0);
        let executor = fixture.executor()?;
        assert!(matches!(submit_status(&executor, &fixture.request).await, Ok(Committed::Status(_))));
        assert_eq!(fixture.audit_count().await?, 1);
        Ok(())
    })
}

#[test]
fn executor_ack_returns_durable_receipt() -> TestResult {
    executor_case("executor_ack_returns_durable_receipt", async |fixture| {
        let executor = fixture.executor()?;
        let receipt = submit_status(&executor, &fixture.request).await.map_err(debug)?;
        let (actor, effects): (String, serde_json::Value) = sqlx::query_as(
            "SELECT admin_id,effects FROM admin_command_ledger WHERE ledger_id=$1::text::uuid",
        )
        .bind(&fixture.request.operation_id)
        .fetch_one(&fixture.harness.pool)
        .await?;
        assert_eq!(actor, fixture.request.operator);
        assert_eq!(effects[0]["world_admission_observed"], serde_json::to_value(receipt)?);
        let mut next_worker = PgConnection::connect(&fixture.url).await?;
        let slot = begin_sql_fixture(&mut next_worker).await?;
        slot.rollback().await?;
        Ok(())
    })
}

#[test]
fn executor_retry_rechecks_after_abort() -> TestResult {
    executor_case("executor_retry_rechecks_after_abort", async |fixture| {
        let blocker = fixture.pause_commit().await?;
        let executor = fixture.executor()?;
        let (result, observed) = tokio::join!(
            submit_status(&executor, &fixture.request),
            fixture.wait_for_blocked_query("COMMIT", true),
        );
        observed?;
        assert!(matches!(result, Err(Failure::IssuedUnknown)));
        fixture.wait_for_blocked_query("COMMIT", false).await?;
        blocker.rollback().await?;
        assert_eq!(fixture.audit_count().await?, 0);
        drop(executor);
        fixture.hold_world().await?;
        let restarted = fixture.executor()?;
        assert!(matches!(submit_status(&restarted, &fixture.request).await,
            Err(Failure::NotIssued(Refusal::HeldWorld))));
        assert_eq!(fixture.audit_count().await?, 0);
        Ok(())
    })
}

#[test]
fn executor_preserves_shorter_database_deadline() -> TestResult {
    use crate::node::offline_admin::submit_on;
    executor_case("executor_preserves_shorter_database_deadline", async |fixture| {
        sqlx::raw_sql(
            "CREATE FUNCTION check_executor_timeout() RETURNS trigger LANGUAGE plpgsql AS
             $$ BEGIN
                 IF (SELECT setting::integer FROM pg_settings WHERE name='transaction_timeout') <> 500 THEN
                     RAISE EXCEPTION 'executor widened the configured database timeout';
                 END IF;
                 RETURN NEW;
             END; $$;
             CREATE TRIGGER check_executor_timeout BEFORE INSERT ON admin_command_ledger
             FOR EACH ROW EXECUTE FUNCTION check_executor_timeout();",
        ).execute(&fixture.harness.pool).await?;
        let mut connection = PgConnection::connect(&fixture.url).await?;
        sqlx::query("SET transaction_timeout = '500ms'")
            .execute(&mut connection)
            .await?;
        let result = submit_on(&mut connection, &fixture.request).await;
        assert!(matches!(result, Ok(Committed::Status(_))), "{result:?}");
        assert_eq!(fixture.audit_count().await?, 1);
        Ok(())
    })
}

#[test]
fn offline_executor_migration_scrubs_grants_and_reapplies() -> TestResult {
    const MIGRATION: &str = include_str!("../../../migrations/3689_offline_world_executor.sql");
    const SNAPSHOT: &str = "SELECT jsonb_build_object(
        'actors', (SELECT jsonb_agg(a ORDER BY executor_login) FROM game_admin_offline_executor_actors a),
        'slot', (SELECT to_jsonb(s) FROM game_admin_offline_executor_slot s WHERE singleton),
        'writer', pg_get_functiondef('game_admin_offline_status(bytea)'::regprocedure),
        'slot_acl', (SELECT proacl FROM pg_proc WHERE oid='game_admin_offline_lock_executor_slot()'::regprocedure),
        'table_acl', (SELECT relacl FROM pg_class WHERE oid='admin_command_ledger'::regclass),
        'legacy_execute', has_function_privilege('oteryn_game_offline_admin', 'game_admin_offline_status(bytea)', 'EXECUTE'),
        'executor_execute', has_function_privilege('oteryn_game_offline_executor', 'game_admin_offline_status(bytea)', 'EXECUTE'))";
    executor_case("offline_executor_migration_scrubs_grants_and_reapplies", async |fixture| {
        let executor = fixture.executor()?;
        assert!(matches!(submit_status(&executor, &fixture.request).await, Ok(Committed::Status(_))));
        drop(executor);
        let pool = &fixture.harness.pool;
        let before: serde_json::Value = sqlx::query_scalar(SNAPSHOT).fetch_one(pool).await?;
        sqlx::raw_sql(
            "GRANT UPDATE ON admin_world_admission TO oteryn_game_offline_executor;
             GRANT UPDATE (admin_id) ON admin_command_ledger TO oteryn_game_offline_executor;
             GRANT EXECUTE ON FUNCTION game_admin_offline_release_cleanup(uuid) TO oteryn_game_offline_executor;
             DO $$ BEGIN
                 EXECUTE format('GRANT CREATE ON DATABASE %I TO oteryn_game_offline_executor', current_database());
             END $$;",
        ).execute(pool).await?;
        for _ in 0..2 {
            let mut tx = pool.begin().await?;
            sqlx::raw_sql(MIGRATION).execute(&mut *tx).await?;
            tx.commit().await?;
            let granted: (bool, bool, bool, bool) = sqlx::query_as(
                "SELECT has_table_privilege('oteryn_game_offline_executor', 'admin_world_admission', 'UPDATE'),
                        has_column_privilege('oteryn_game_offline_executor', 'admin_command_ledger', 'admin_id', 'UPDATE'),
                        has_function_privilege('oteryn_game_offline_executor', 'game_admin_offline_release_cleanup(uuid)', 'EXECUTE'),
                        has_database_privilege('oteryn_game_offline_executor', current_database(), 'CREATE')",
            ).fetch_one(pool).await?;
            assert_eq!(granted, (false, false, false, false));
            let after: serde_json::Value = sqlx::query_scalar(SNAPSHOT).fetch_one(pool).await?;
            assert_eq!(after, before);
        }
        assert_eq!(fixture.audit_count().await?, 1);
        Ok(())
    })
}

#[test]
fn offline_executor_rollback_restores_legacy_writer() -> TestResult {
    const RESTORE: &str = include_str!("../../../../../docs/contracts/admin-control/offline/restore-legacy-world-sql.sql");
    executor_case("offline_executor_rollback_restores_legacy_writer", async |fixture| {
        let pool = &fixture.harness.pool;
        let mut request = fixture.request.clone();
        request.operator = "oteryn_game_offline_admin".into();
        let bytes = oteryn_admin_contracts::canonical(&request).map_err(debug)?;
        let mut legacy = pool.begin().await?;
        sqlx::query("SET LOCAL SESSION AUTHORIZATION oteryn_game_offline_admin")
            .execute(&mut *legacy).await?;
        let before = sqlx::query("SELECT game_admin_offline_status($1)")
            .bind(&bytes).execute(&mut *legacy).await;
        assert!(matches!(before, Err(error) if error.as_database_error().and_then(|error| error.code()).as_deref() == Some("42501")));
        legacy.rollback().await?;

        sqlx::raw_sql(RESTORE).execute(pool).await?;
        let mut legacy = pool.begin().await?;
        sqlx::query("SET LOCAL SESSION AUTHORIZATION oteryn_game_offline_admin")
            .execute(&mut *legacy).await?;
        let ledger: Vec<(i64, Vec<u8>, bool)> = sqlx::query_as(
            "SELECT version,checksum,success FROM _sqlx_migrations ORDER BY version",
        ).fetch_all(&mut *legacy).await?;
        let expected: Vec<_> = oteryn_gameplay_durability::GAME_MIGRATOR.iter()
            .filter(|migration| migration.version != 3689)
            .map(|migration| (migration.version, migration.checksum.to_vec(), true)).collect();
        assert_eq!(ledger, expected);
        sqlx::query("SELECT game_admin_offline_request($1)").bind(&bytes).execute(&mut *legacy).await?;
        let sqlx::types::Json(report): sqlx::types::Json<crate::node::offline_admin::WorldReport> =
            sqlx::query_scalar("SELECT game_admin_offline_status($1)")
                .bind(bytes).fetch_one(&mut *legacy).await?;
        legacy.commit().await?;
        assert_eq!(report.operation_id, request.operation_id);
        let actor: String = sqlx::query_scalar("SELECT admin_id FROM admin_command_ledger WHERE ledger_id=$1::text::uuid")
            .bind(&request.operation_id).fetch_one(pool).await?;
        assert_eq!(actor, request.operator);
        let acl: (bool, bool) = sqlx::query_as(
            "SELECT has_function_privilege('oteryn_game_offline_admin', 'game_admin_offline_status(bytea)', 'EXECUTE'),
                    has_function_privilege('oteryn_game_offline_executor', 'game_admin_offline_status(bytea)', 'EXECUTE')",
        ).fetch_one(pool).await?;
        assert_eq!(acl, (true, false));
        Ok(())
    })
}
