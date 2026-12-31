// NODEBOOT-1: a step that found the single holder busy retries when the holder is returned.

/// Run one semantic pass that keeps the holder for `hold`.
async fn hold_holder(
    root: &super::DurabilityRoot,
    hold: std::time::Duration,
) -> Result<(), crate::durability::DurabilityError> {
    root.try_issue_semantic_pass()?
        .run(move |_holder, _deadline| {
            Box::pin(async move {
                tokio::time::sleep(hold).await;
                Ok(())
            })
        })
        .await
}

async fn ready_root(database_url: &str) -> Result<super::DurabilityRoot, Box<dyn Error>> {
    let root = super::DurabilityRoot::connect_test_runtime(database_url)?;
    if !root.maintain_ready_once().await? {
        return Err("the holder was not established".into());
    }
    Ok(root)
}

#[test]
fn dropped_raw_checkout_replenishes_the_single_holder() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("dropped_raw_holder").await?;
        let root = ready_root(&url).await?;
        let mut holder = root.try_acquire_ready()?;
        holder.close_on_drop();
        drop(holder);
        eprintln!("HOLDER_PG dropped_raw_checkout");
        let recovered = tokio::time::timeout(super::ROOT_RECOVERY_WINDOW, async {
            loop {
                let returned = root.holder_return_notification();
                if root.is_ready() {
                    break;
                }
                returned.await;
            }
        })
        .await;
        database.cleanup(&root.pool).await?;
        assert!(
            recovered.is_ok(),
            "bounded cleanup left the raw holder pool empty"
        );
        Ok(())
    })
}

#[test]
fn idle_predecessor_does_not_delay_holder_replacement() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("idle_other_session").await?;
        let mut unrelated = PgConnection::connect(&url).await?;
        let root = ready_root(&url).await?;
        assert_eq!(
            sqlx::query_scalar::<_, i32>("SELECT 1")
                .fetch_one(&mut unrelated)
                .await?,
            1
        );
        eprintln!("HOLDER_PG unrelated_idle_session");
        unrelated.close().await?;
        database.cleanup(&root.pool).await
    })
}

#[test]
fn idle_same_slot_predecessor_fences_while_distinct_slot_stays_ready() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("idle_fenced_session").await?;
        let predecessor = super::DurabilityRoot::connect_test_runtime_with_slot(&url, 101)?;
        predecessor.await_ready().await?;
        let replacement = super::DurabilityRoot::connect_test_runtime_with_slot(&url, 101)?;
        let other = super::DurabilityRoot::connect_test_runtime_with_slot(&url, 102)?;
        assert_unavailable_by(&replacement, Duration::from_millis(150)).await?;
        other.await_ready().await?;
        assert_unavailable_by(&replacement, Duration::from_millis(150)).await?;
        assert!(predecessor.is_ready() && other.is_ready());
        predecessor.close_test_pools().await;
        observe_recovery(&replacement).await?;
        eprintln!("HOLDER_PG idle_same_slot_and_distinct_slot");
        other.close_test_pools().await;
        database.cleanup(&replacement.pool).await
    })
}

#[test]
fn retired_raw_checkout_does_not_expose_its_locks_to_the_next_pass() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("retired_raw_holder_locks").await?;
        let root = ready_root(&url).await?;
        let mut blocker = PgConnection::connect(&url).await?;
        sqlx::query("SELECT pg_advisory_lock(2)")
            .execute(&mut blocker)
            .await?;
        let mut holder = root.try_acquire_ready()?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *holder)
            .await?;
        let mut tx = sqlx::Connection::begin(&mut *holder).await?;
        sqlx::query("SELECT pg_advisory_xact_lock(1)")
            .execute(&mut *tx)
            .await?;
        sqlx::query("SET ROLE pg_read_all_data")
            .execute(&mut *tx)
            .await?;
        let mut blocked =
            Box::pin(sqlx::query("SELECT pg_advisory_xact_lock(2)").execute(&mut *tx));
        tokio::select! {
            result = &mut blocked => return Err(format!("raw query finished early: {result:?}").into()),
            seen = wait_for_blocker(&mut blocker, pid) => seen?,
        }
        assert!(!root.is_ready());
        drop(blocked);
        drop(tx);
        let returned = holder
            .return_to_pool_observed_until(std::time::Instant::now())
            .await;
        assert_eq!(
            returned,
            sqlx::pool::PoolConnectionReturnDisposition::RetiredClosed
        );
        observe_recovery(&root).await?;
        let mut successor = root.try_acquire_ready()?;
        assert!(
            sqlx::query_scalar::<_, bool>("SELECT pg_try_advisory_xact_lock(1)")
                .fetch_one(&mut *successor)
                .await?
        );
        eprintln!("HOLDER_PG retired_raw_precommit_timeout_after_set_role");
        drop(successor);
        blocker.close().await?;
        database.cleanup(&root.pool).await
    })
}

// HOLDER1: a COMMIT blocked behind a lock ends by its pass deadline; it never
// waits forever. PostgreSQL rolls it back, and the holder recovers.
#[test]
fn blocked_commit_ends_by_its_deadline_without_landing_its_write() -> TestResult {
    run_holder_postgres_test(async {
        use crate::durability::DurabilityError;
        let (database, url) = migrated_database("holder_blocked_commit").await?;
        let root = ready_root(&url).await?;
        let mut blocker = PgConnection::connect(&url).await?;
        sqlx::raw_sql(
            "CREATE TABLE holder_commit_probe (id integer PRIMARY KEY);
             CREATE FUNCTION holder_commit_wait() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN PERFORM pg_advisory_xact_lock(3); RETURN NEW; END $$;
             CREATE CONSTRAINT TRIGGER holder_commit_wait AFTER INSERT ON holder_commit_probe
             DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION holder_commit_wait();
             SELECT pg_advisory_lock(3);",
        )
        .execute(&mut blocker)
        .await?;
        let (backend, pid) = tokio::sync::oneshot::channel();
        let pass = root.try_issue_semantic_pass()?;
        let write = tokio::spawn(pass.run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = super::begin_semantic_transaction(holder, deadline).await?;
                let pid = sqlx::query_scalar("SELECT pg_backend_pid()")
                    .fetch_one(&mut *tx)
                    .await?;
                let _ = backend.send(pid);
                sqlx::query("INSERT INTO holder_commit_probe VALUES (1)")
                    .execute(&mut *tx)
                    .await?;
                super::commit_semantic_transaction(tx, deadline).await
            })
        }));
        let pid: i32 = pid.await?;
        wait_for_blocker(&mut blocker, pid).await?;
        assert!(matches!(
            write.await?,
            Err(DurabilityError::CommitOutcomeUnknown)
        ));
        // The blocker still holds its lock: the COMMIT ends on its own server-side bound.
        tokio::time::timeout(super::COMMIT_SERVER_GRACE * 2, async {
            while sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT FROM pg_stat_activity WHERE pid = $1 AND state = 'active')",
            )
            .bind(pid)
            .fetch_one(&mut blocker)
            .await?
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Ok::<(), sqlx::Error>(())
        })
        .await??;
        blocker.close().await?;
        observe_recovery(&root).await?;
        let mut successor = root.try_acquire_ready()?;
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM holder_commit_probe")
                .fetch_one(&mut *successor)
                .await?,
            0
        );
        drop(successor);
        database.cleanup(&root.pool).await
    })
}

// HOLDER1: the holder's own session bounds are not a caller bound. A boot pass
// deadline longer than them still bounds the whole transaction.
#[test]
fn boot_pass_transaction_outlasts_the_holder_session_transaction_bound() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_boot_transaction").await?;
        let root = ready_root(&url).await?;
        let _boot = root.boot_pass_deadline(Duration::from_secs(6));
        let pass = root.try_issue_semantic_pass()?;
        let started = std::time::Instant::now();
        let committed = pass
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::begin_semantic_transaction(holder, deadline).await?;
                    for _ in 0..3 {
                        sqlx::query("SELECT pg_sleep(0.9)")
                            .execute(&mut *tx)
                            .await?;
                    }
                    super::commit_semantic_transaction(tx, deadline).await
                })
            })
            .await;
        assert!(
            committed.is_ok(),
            "the boot pass ended early: {committed:?}"
        );
        assert!(started.elapsed() >= Duration::from_millis(2_700));
        database.cleanup(&root.pool).await
    })
}

// HOLDER1: a boot pass may stay idle in its transaction for longer than the
// holder's session idle bound while its own deadline lasts.
#[test]
fn boot_pass_idle_transaction_outlasts_the_holder_session_idle_bound() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_boot_idle").await?;
        let root = ready_root(&url).await?;
        let _boot = root.boot_pass_deadline(Duration::from_secs(6));
        let pass = root.try_issue_semantic_pass()?;
        let committed = pass
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = super::begin_semantic_transaction(holder, deadline).await?;
                    sqlx::query("SELECT 1").execute(&mut *tx).await?;
                    tokio::time::sleep(Duration::from_millis(2_500)).await;
                    sqlx::query("SELECT 1").execute(&mut *tx).await?;
                    super::commit_semantic_transaction(tx, deadline).await
                })
            })
            .await;
        assert!(
            committed.is_ok(),
            "the idle boot pass ended early: {committed:?}"
        );
        database.cleanup(&root.pool).await
    })
}

// HOLDER1: a holder retired by an unknown COMMIT outcome stays checked out
// until its drain closes it; the root must show recovery demand meanwhile.
#[test]
fn ambiguous_commit_retirement_is_recovery_demand_until_the_root_is_ready() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_ambiguous_demand").await?;
        let root = ready_root(&url).await?;
        let pass = root.try_issue_semantic_pass()?;
        let (committed, stalled) =
            super::with_stalled_commit_response(pass.run(move |holder, deadline| {
                Box::pin(async move {
                    let tx = super::begin_semantic_transaction(holder, deadline).await?;
                    super::commit_semantic_transaction(tx, deadline).await
                })
            }))
            .await;
        assert!(stalled, "the pass must reach the stalled COMMIT");
        assert!(
            matches!(
                committed,
                Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
            ),
            "{committed:?}"
        );
        assert!(
            root.is_ready() || root.has_ready_demand(),
            "a root that is not ready after an ambiguous COMMIT must show recovery demand"
        );
        assert!(root.maintain_ready_once().await?);
        assert!(root.is_ready());
        database.cleanup(&root.pool).await
    })
}

// HOLDER1: a pass that ends at its deadline without using the holder returns a healthy
// holder; a zero release budget retired it and left the root to win its fence again.
#[test]
fn pass_at_its_deadline_keeps_a_healthy_holder() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_deadline_release").await?;
        let root = ready_root(&url).await?;
        let ended = root
            .try_issue_semantic_pass()?
            .run(move |_holder, deadline| {
                Box::pin(async move {
                    tokio::time::sleep_until(deadline).await;
                    Ok(())
                })
            })
            .await;
        eprintln!("HOLDER_PG deadline_release ended={ended:?}");
        let ready = root.is_ready();
        database.cleanup(&root.pool).await?;
        assert!(ready, "a healthy holder was retired at its pass deadline");
        Ok(())
    })
}

fn run_holder_postgres_test(
    future: impl Future<Output = TestResult> + Send + 'static,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run_postgres_test(future).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "holder test thread panicked")?
        .map_err(Into::into)
}

async fn assert_unavailable_by(root: &super::DurabilityRoot, budget: Duration) -> TestResult {
    let deadline = tokio::time::Instant::now() + budget;
    assert!(matches!(
        root.await_ready_by(deadline).await,
        Err(crate::durability::DurabilityError::RootNotReady)
    ));
    assert!(tokio::time::Instant::now() >= deadline);
    assert!(!root.is_ready());
    assert!(root.try_acquire_ready().is_err());
    Ok(())
}

async fn observe_recovery(root: &super::DurabilityRoot) -> TestResult {
    tokio::time::timeout(super::ROOT_RECOVERY_WINDOW, async {
        loop {
            let returned = root.holder_return_notification();
            if root.is_ready() {
                break;
            }
            returned.await;
        }
    })
    .await?;
    Ok(())
}

async fn wait_for_blocker(connection: &mut PgConnection, pid: i32) -> TestResult {
    tokio::time::timeout(super::DB_PASS_DEADLINE, async {
        loop {
            if sqlx::query_scalar::<_, bool>("SELECT cardinality(pg_blocking_pids($1)) > 0")
                .bind(pid)
                .fetch_one(&mut *connection)
                .await?
            {
                return Ok::<(), sqlx::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await??;
    Ok(())
}

#[test]
fn postgres_transaction_timeout_classifies_as_retryable_statement() -> TestResult {
    run_postgres_test(async {
        let (database, url) = migrated_database("holder_transaction_timeout").await?;
        let root = ready_root(&url).await?;
        let result = root
            .try_issue_semantic_pass()?
            .run(|holder, _| {
                Box::pin(async move {
                    // PostgreSQL starts the timer at BEGIN. The normal semantic
                    // opener sets a different budget, so open this transaction directly.
                    sqlx::query("SET statement_timeout = 0")
                        .execute(&mut **holder)
                        .await?;
                    sqlx::query("SET transaction_timeout = '100ms'")
                        .execute(&mut **holder)
                        .await?;
                    let mut tx = sqlx::Connection::begin(&mut **holder).await?;
                    let result = sqlx::query("SELECT pg_sleep(1)").execute(&mut *tx).await;
                    assert!(
                        matches!(&result, Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("25P04")),
                        "the transaction timer must terminate the PostgreSQL connection"
                    );
                    result?;
                    Ok(())
                })
            })
            .await;
        assert!(
            matches!(
                result,
                Err(crate::durability::DurabilityError::Database(
                    crate::durability::SqlxFailureClass::RetryableStatement
                ))
            ),
            "expected PostgreSQL transaction_timeout classification, got {result:?}"
        );
        database.cleanup(&root.pool).await
    })
}

#[test]
fn postgres_backend_termination_reestablishes_the_single_holder() -> TestResult {
    run_postgres_test(async {
        let (database, url) = migrated_database("holder_backend_termination").await?;
        let root = ready_root(&url).await?;
        let mut killer = PgConnection::connect(&url).await?;
        let mut killed_pid = None;
        let result = root
            .try_issue_semantic_pass()?
            .run_with_context(
                &mut (&mut killer, &mut killed_pid),
                |holder, deadline, (killer, killed_pid)| {
                    Box::pin(async move {
                        let mut tx = super::begin_semantic_transaction(holder, deadline).await?;
                        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                            .fetch_one(&mut *tx)
                            .await?;
                        let killed: bool =
                            sqlx::query_scalar("SELECT pg_terminate_backend($1, 1000)")
                                .bind(pid)
                                .fetch_one(&mut **killer)
                                .await?;
                        assert!(
                            killed,
                            "the second connection must terminate the holder backend"
                        );
                        **killed_pid = Some(pid);
                        sqlx::query("SELECT 1").execute(&mut *tx).await?;
                        Ok(())
                    })
                },
            )
            .await;
        let killed_pid = killed_pid.ok_or("test never terminated the checked-out backend")?;
        assert!(
            matches!(
                result,
                Err(crate::durability::DurabilityError::Database(
                    crate::durability::SqlxFailureClass::Transport
                        | crate::durability::SqlxFailureClass::ServerCondition
                ))
            ),
            "expected an issued SQL failure after backend termination, got {result:?}"
        );
        // Observe autonomous recovery without another checkout or readiness demand.
        tokio::time::timeout(super::ROOT_RECOVERY_WINDOW, async {
            loop {
                let returned = root.holder_return_notification();
                if root.is_ready() {
                    break;
                }
                returned.await;
            }
        })
        .await?;
        let new_pid: i32 = root
            .try_issue_semantic_pass()?
            .run(|holder, _| {
                Box::pin(async move {
                    Ok(sqlx::query_scalar("SELECT pg_backend_pid()")
                        .fetch_one(&mut **holder)
                        .await?)
                })
            })
            .await?;
        assert_ne!(new_pid, killed_pid);
        killer.close().await?;
        let value: i32 = root
            .try_issue_semantic_pass()?
            .run(|holder, _| {
                Box::pin(async move {
                    Ok(sqlx::query_scalar("SELECT 1")
                        .fetch_one(&mut **holder)
                        .await?)
                })
            })
            .await?;
        assert_eq!(value, 1);
        database.cleanup(&root.pool).await
    })
}

#[test]
fn issued_read_commit_failure_is_preserved_and_recovers_postgres() -> TestResult {
    run_postgres_test(async {
        let (database, url) = migrated_database("holder_read_commit").await?;
        let root = ready_root(&url).await?;
        let armed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let result = super::with_commit_transport_loss(std::sync::Arc::clone(&armed), async {
            root.try_issue_semantic_pass()?
                .run(|holder, deadline| {
                    Box::pin(async move {
                        let mut tx = super::begin_observation_transaction(holder, deadline).await?;
                        sqlx::query("SELECT 1").execute(&mut *tx).await?;
                        super::commit_semantic_read(tx, deadline).await
                    })
                })
                .await
        })
        .await;
        assert!(!armed.load(std::sync::atomic::Ordering::Acquire));
        assert!(matches!(
            result,
            Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
        ));
        tokio::time::timeout(super::ROOT_RECOVERY_WINDOW, async {
            loop {
                let returned = root.holder_return_notification();
                if root.is_ready() {
                    break;
                }
                returned.await;
            }
        })
        .await?;
        database.cleanup(&root.pool).await
    })
}

#[test]
fn foreground_admission_recovers_a_holder_retired_after_a_successful_pass() -> TestResult {
    run_postgres_test(async {
        let (database, url) = migrated_database("holder_foreground_retired").await?;
        let root = ready_root(&url).await?;
        root.try_issue_semantic_pass()?
            .run(|_holder, _| Box::pin(async { Ok(()) }))
            .await?;
        root.try_acquire_ready()?.close().await?;
        assert!(!root.is_ready());
        assert!(matches!(
            root.try_issue_semantic_pass(),
            Err(crate::durability::DurabilityError::RootNotReady)
        ));
        let value: i32 = root
            .issue_ready_semantic_pass()
            .await?
            .run(|holder, _| {
                Box::pin(async move {
                    Ok(sqlx::query_scalar("SELECT 1")
                        .fetch_one(&mut **holder)
                        .await?)
                })
            })
            .await?;
        assert_eq!(value, 1);
        database.cleanup(&root.pool).await
    })
}

#[test]
fn foreground_admission_waits_for_the_busy_holder() -> TestResult {
    run_postgres_test(async {
        let (database, url) = migrated_database("holder_foreground_busy").await?;
        let root = ready_root(&url).await?;
        let holder = root.try_acquire_ready()?;
        assert!(
            !root.has_ready_demand(),
            "a healthy checkout is not maintenance demand"
        );
        let started = std::time::Instant::now();
        let release = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            drop(holder);
        });
        let pass = root.issue_ready_semantic_pass().await?;
        assert!(started.elapsed() >= std::time::Duration::from_millis(100));
        let value: i32 = pass
            .run(|holder, _| {
                Box::pin(async move {
                    Ok(sqlx::query_scalar("SELECT 1")
                        .fetch_one(&mut **holder)
                        .await?)
                })
            })
            .await?;
        assert_eq!(value, 1);
        release.await?;
        database.cleanup(&root.pool).await
    })
}

#[test]
fn a_refused_step_of_one_turn_waits_for_the_holder_under_the_spell_lane() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_step_turn").await?;
        let root = ready_root(&url).await?;
        let hold = Duration::from_millis(200);
        let step = async || {
            root.issue_step_pass()
                .await?
                .run(|_, _| Box::pin(async { Ok(()) }))
                .await
        };
        let soon = |time| tokio::time::Instant::now() + time;
        let ticket = root.holder_waiter_by(soon(Duration::from_secs(5)));
        let lane = crate::durability::db::NoHolderWait::enter();

        let (held, refused) = tokio::join!(hold_holder(&root, hold), step());
        held?;
        assert!(refused.is_err(), "outside a turn a step has one attempt");

        let (held, (stepped, busy)) = tokio::join!(
            hold_holder(&root, hold),
            super::DurabilityRoot::with_step_turns(soon(Duration::from_secs(5)), step())
        );
        held?;
        stepped?;
        assert!(busy.is_none());

        let (held, (stepped, busy)) = tokio::join!(
            hold_holder(&root, hold),
            super::DurabilityRoot::with_step_turns(soon(hold / 4), step())
        );
        held?;
        assert!(stepped.is_err(), "the turn bounds the wait");
        assert!(busy.is_some_and(|step| step.file().ends_with("holder_retry_tests.rs")));
        drop((lane, ticket));
        database.cleanup(&root.pool).await
    })
}

#[test]
fn foreground_admission_is_bounded_and_preserves_recovery_demand() -> TestResult {
    run_postgres_test(async {
        let (database, url) = migrated_database("holder_foreground_budget").await?;
        let root = ready_root(&url).await?;
        let holder = root.try_acquire_ready()?;
        let started = std::time::Instant::now();
        let result = tokio::time::timeout(
            super::ROOT_RECOVERY_WINDOW + std::time::Duration::from_secs(1),
            root.issue_ready_semantic_pass(),
        )
        .await?;
        let error = result
            .err()
            .ok_or("busy root was admitted past its budget")?;
        assert!(
            matches!(error, crate::durability::DurabilityError::RootNotReady),
            "{error:?}"
        );
        assert!(started.elapsed() >= super::ROOT_RECOVERY_WINDOW);
        assert!(root.has_ready_demand());
        drop(holder);
        root.await_ready().await?;
        database.cleanup(&root.pool).await
    })
}

#[test]
fn a_busy_holder_retry_starts_when_the_holder_is_returned() -> TestResult {
    run_postgres_test(async {
        let (database, database_url) = migrated_database("holder_retry_returned").await?;
        let root = ready_root(&database_url).await?;
        let pass = tokio::spawn({
            let root = root.clone();
            async move { hold_holder(&root, std::time::Duration::from_millis(300)).await }
        });
        tokio::task::yield_now().await;
        assert!(matches!(
            root.try_acquire_ready(),
            Err(crate::durability::DurabilityError::RootNotReady)
        ));
        let started = tokio::time::Instant::now();
        root.wait_holder_retry(
            started + std::time::Duration::from_millis(50),
            started + std::time::Duration::from_secs(5),
        )
        .await;
        let waited = started.elapsed();
        assert!(waited < std::time::Duration::from_secs(2), "{waited:?}");
        assert!(root.try_acquire_ready().is_ok());
        pass.await??;
        database.cleanup(&root.pool).await
    })
}

#[test]
fn an_idle_holder_retry_waits_the_whole_backoff() -> TestResult {
    run_postgres_test(async {
        let (database, database_url) = migrated_database("holder_retry_idle").await?;
        let root = ready_root(&database_url).await?;
        let started = tokio::time::Instant::now();
        let latest = started + std::time::Duration::from_millis(200);
        root.wait_holder_retry(started + std::time::Duration::from_millis(50), latest)
            .await;
        assert!(tokio::time::Instant::now() >= latest);
        assert!(root.is_ready());
        database.cleanup(&root.pool).await
    })
}

#[test]
fn a_holder_retry_never_establishes_the_holder() -> TestResult {
    run_postgres_test(async {
        let (database, database_url) = migrated_database("holder_retry_absent").await?;
        let root = super::DurabilityRoot::connect_test_runtime(&database_url)?;
        let started = tokio::time::Instant::now();
        let latest = started + std::time::Duration::from_millis(200);
        root.wait_holder_retry(started + std::time::Duration::from_millis(50), latest)
            .await;
        assert!(tokio::time::Instant::now() >= latest);
        assert_eq!(root.pool.size(), 0);
        assert!(matches!(
            root.try_acquire_ready(),
            Err(crate::durability::DurabilityError::RootNotReady)
        ));
        database.cleanup(&root.pool).await
    })
}

/// A scheduled owner retries immediately after returning the holder, without the
/// old artificial 1 ms gap. A foreground demand remains visible until checkout.
#[test]
fn a_busy_holder_retry_wins_against_background_passes() -> TestResult {
    run_postgres_test(async {
        let (database, database_url) = migrated_database("holder_retry_contended").await?;
        let root = ready_root(&database_url).await?;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let first_background = root.try_issue_background_semantic_pass()?;
        let background = tokio::spawn({
            let root = root.clone();
            let stop = std::sync::Arc::clone(&stop);
            async move {
                first_background
                    .run(|_, _| Box::pin(async { Ok(()) }))
                    .await?;
                while !stop.load(Ordering::Acquire) {
                    match root.try_issue_background_semantic_pass() {
                        Ok(pass) => {
                            pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
                        }
                        Err(crate::durability::DurabilityError::RootNotReady) => {
                            tokio::task::yield_now().await;
                        }
                        Err(error) => return Err(error),
                    }
                }
                Ok::<(), crate::durability::DurabilityError>(())
            }
        });
        for _ in 0..10 {
            let _foreground = root.foreground_demand()?;
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                match hold_holder(&root, std::time::Duration::from_millis(1)).await {
                    Ok(()) => break,
                    Err(crate::durability::DurabilityError::RootNotReady) => {
                        let now = tokio::time::Instant::now();
                        assert!(now < deadline, "the step never got the holder");
                        root.wait_holder_retry(
                            now + std::time::Duration::from_millis(50),
                            (now + std::time::Duration::from_millis(200)).min(deadline),
                        )
                        .await;
                    }
                    Err(error) => return Err(error.into()),
                }
            }
        }
        stop.store(true, Ordering::Release);
        background.await??;
        database.cleanup(&root.pool).await
    })
}

/// One login of many passes against owners that ask again at once. Its queue place brings it
/// through within the admission window; the same login on a plain backoff does not get there.
#[test]
fn a_login_of_many_passes_finishes_against_fast_retriers() -> TestResult {
    use crate::durability::DurabilityError;
    const LOGIN_PASSES: usize = 59;
    const LOGIN_WINDOW: Duration = Duration::from_secs(5);
    const PASS: Duration = Duration::from_millis(2);

    async fn login(root: &super::DurabilityRoot, queued: bool) -> Result<(), DurabilityError> {
        let backoff = Duration::from_millis(50);
        let deadline = tokio::time::Instant::now() + LOGIN_WINDOW;
        let mut place = None;
        for _ in 0..LOGIN_PASSES {
            loop {
                match hold_holder(root, PASS).await {
                    Ok(()) => break,
                    Err(DurabilityError::RootNotReady) if queued => {
                        if place.is_none() {
                            place = root.holder_waiter_by(deadline);
                        }
                        let now = tokio::time::Instant::now();
                        root.wait_holder_turn(now, now + backoff).await;
                    }
                    Err(DurabilityError::RootNotReady) => tokio::time::sleep(backoff).await,
                    Err(error) => return Err(error),
                }
            }
            // Work between two passes.
            tokio::task::yield_now().await;
        }
        Ok(())
    }

    run_postgres_test(async {
        let (database, database_url) = migrated_database("holder_login_retriers").await?;
        let root = ready_root(&database_url).await?;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let retriers: Vec<_> = (0..8)
            .map(|_| {
                let root = root.clone();
                let stop = std::sync::Arc::clone(&stop);
                tokio::spawn(async move {
                    while !stop.load(Ordering::Acquire) {
                        match hold_holder(&root, PASS).await {
                            Ok(()) => {}
                            Err(DurabilityError::RootNotReady) => tokio::task::yield_now().await,
                            Err(error) => return Err(error),
                        }
                    }
                    Ok::<(), DurabilityError>(())
                })
            })
            .collect();
        let started = std::time::Instant::now();
        let queued = tokio::time::timeout(LOGIN_WINDOW, login(&root, true)).await;
        eprintln!(
            "LOGIN_AGAINST_RETRIERS queued_ms={}",
            started.elapsed().as_millis()
        );
        let plain = tokio::time::timeout(LOGIN_WINDOW, login(&root, false)).await;
        stop.store(true, Ordering::Release);
        for retrier in retriers {
            retrier.await??;
        }
        queued.map_err(|_| "the queued login did not finish in the admission window")??;
        assert!(plain.is_err(), "a plain backoff is expected to starve");
        database.cleanup(&root.pool).await
    })
}

#[test]
fn foreground_demand_survives_holder_return_without_background_gap() -> TestResult {
    run_postgres_test(async {
        let (database, url) = migrated_database("holder_foreground_no_gap").await?;
        let root = ready_root(&url).await?;
        let background = root.clone();
        let held = background.try_issue_background_semantic_pass()?;
        let foreground = root.foreground_demand()?;
        let started = tokio::time::Instant::now();
        let waiting = root.wait_holder_retry(started, started + super::ROOT_RECOVERY_WINDOW);
        tokio::pin!(waiting);
        let polled = std::future::poll_fn(|cx| {
            std::task::Poll::Ready(std::future::Future::poll(waiting.as_mut(), cx))
        })
        .await;
        assert!(polled.is_pending());
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        // No yield/sleep after return: reproduce the overdue scheduler's immediate
        // retake while the foreground owner has not been polled again yet.
        for _ in 0..16 {
            assert!(matches!(
                background.try_issue_background_semantic_pass(),
                Err(crate::durability::DurabilityError::RootNotReady)
            ));
        }
        waiting.await;
        let value: i32 = root
            .try_issue_semantic_pass()?
            .run(|holder, _| {
                Box::pin(async move {
                    Ok(sqlx::query_scalar("SELECT 1")
                        .fetch_one(&mut **holder)
                        .await?)
                })
            })
            .await?;
        assert_eq!(value, 1);
        drop(foreground);
        background
            .try_issue_background_semantic_pass()?
            .run(|_, _| Box::pin(async { Ok(()) }))
            .await?;
        assert_eq!(root.pool.size(), 1);
        database.cleanup(&root.pool).await
    })
}

/// A raid wave is several passes. With one attempt each, a held holder ended the drive.
#[test]
fn every_pass_of_a_due_background_step_waits_for_the_busy_holder() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_due_background_step").await?;
        let root = ready_root(&url).await?;
        let hold = Duration::from_millis(200);
        let pass = async |due: bool| {
            let issued = if due {
                root.issue_due_step_pass().await?
            } else {
                root.try_issue_semantic_pass()?
            };
            issued.run(|_, _| Box::pin(async { Ok(()) })).await
        };

        let (held, single) = tokio::join!(
            hold_holder(&root, hold),
            super::DurabilityRoot::with_background_holder(pass(false))
        );
        held?;
        assert!(single.is_err(), "one attempt meets the held holder");

        // Each pass of the step finds the holder taken again.
        for _ in 0..3 {
            let (held, step) = tokio::join!(
                hold_holder(&root, hold),
                super::DurabilityRoot::with_background_holder(pass(true))
            );
            held?;
            step?;
        }

        let (held, foreground) = tokio::join!(hold_holder(&root, hold), pass(true));
        held?;
        assert!(foreground.is_err(), "a foreground caller keeps one attempt");
        database.cleanup(&root.pool).await
    })
}

#[test]
fn background_fairness_window_serves_idle_holder_despite_a_waiting_ticket() -> TestResult {
    run_postgres_test(async {
        let (database, url) = migrated_database("holder_background_waiting_ticket").await?;
        let root = ready_root(&url).await?;
        let foreground = root.foreground_demand()?;
        let deadline = tokio::time::Instant::now() + super::ROOT_RECOVERY_WINDOW * 2;
        // A different retry owner keeps its ticket while the scheduler asks for a pass.
        // Its operation budget must outlast the wait for background eligibility.
        let ticket = tokio::spawn({
            let root = root.clone();
            async move {
                let waiter = root.holder_waiter_by(deadline + super::ROOT_RECOVERY_WINDOW);
                (super::holder_queue::current_owner(), waiter)
            }
        });
        let (ticket_owner, ticket) = ticket.await?;
        let ticket = ticket.ok_or("waiting owner's ticket")?;
        assert!(root.pool.num_idle() > 0);
        let ordinary_turn = || -> Result<super::Turn, Box<dyn Error>> {
            let now = tokio::time::Instant::now();
            let mut queue = root.holder_queue.lock().map_err(|_| "holder queue")?;
            queue.returned(now);
            Ok(queue.turn(super::holder_queue::current_owner(), now))
        };
        assert_eq!(
            ordinary_turn()?,
            super::Turn::Kept,
            "a returned holder goes to the ticket"
        );
        assert!(
            matches!(
                root.try_issue_semantic_pass(),
                Err(crate::durability::DurabilityError::RootNotReady)
            ),
            "a checkout at the return is refused for the ticket"
        );
        assert!(
            matches!(
                root.try_issue_background_semantic_pass(),
                Err(crate::durability::DurabilityError::RootNotReady)
            ),
            "tickets keep priority before the fairness window expires"
        );
        // The foreground keeps asking, so only the end of the window makes background eligible.
        tokio::time::timeout_at(deadline, async {
            loop {
                let _asked = root.foreground_demand()?;
                if root.background_holder_ready() {
                    return Ok::<_, Box<dyn Error>>(());
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .map_err(|_| "background never became eligible while the FIFO ticket was live")??;
        // The ticket's owner never came for the idle holder. It orders the queue, but it does
        // not keep the connection idle against an owner that asks now.
        root.try_issue_semantic_pass()?
            .run(|_, _| Box::pin(async { Ok(()) }))
            .await?;
        let pass = root.try_issue_background_semantic_pass();
        assert!(
            pass.is_ok(),
            "expired fairness window must serve background despite a waiting ticket"
        );
        let value: i32 = pass?
            .run(|holder, _| {
                Box::pin(async move {
                    Ok(sqlx::query_scalar("SELECT 1")
                        .fetch_one(&mut **holder)
                        .await?)
                })
            })
            .await?;
        assert_eq!(value, 1);
        assert!(
            matches!(
                root.try_issue_background_semantic_pass(),
                Err(crate::durability::DurabilityError::RootNotReady)
            ),
            "one background pass renews foreground preference"
        );
        // The owner looks at the holder again, so the returns above do not count as offers that it
        // left unanswered. How many of them are counted by now depends on the returning tasks.
        root.holder_queue
            .lock()
            .map_err(|_| "holder queue")?
            .attending(ticket_owner);
        assert_eq!(
            ordinary_turn()?,
            super::Turn::Kept,
            "background service must preserve the waiting ticket"
        );
        assert!(
            matches!(
                root.try_issue_semantic_pass(),
                Err(crate::durability::DurabilityError::RootNotReady)
            ),
            "the ticket still holds an ordinary checkout back"
        );
        drop(ticket);
        drop(foreground);
        database.cleanup(&root.pool).await
    })
}

// NBHOLD-1: scheduled work also uses ordinary passes (journal, Character, etc.).
#[test]
fn nbhold_scheduled_ordinary_passes_yield_to_foreground_within_command_window() -> TestResult {
    run_postgres_test(async {
        let (database, url) = migrated_database("nbhold_ordinary_background").await?;
        let root = ready_root(&url).await?;
        let held = root.try_issue_semantic_pass()?;
        let foreground = root.foreground_demand()?;
        let ticket = root.holder_waiter();
        let (returned, release) = tokio::sync::oneshot::channel();
        let background = root.spawn_task({
            let root = root.clone();
            async move {
                super::DurabilityRoot::with_background_holder(async {
                    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                    // Reproduce a background continuation polled first on every return.
                    // Its journal reads spawn onto the root runtime as well.
                    for _ in 0..16 {
                        let root_in = root.clone();
                        let acquired = root
                            .spawn_task(async move {
                                match root_in.try_issue_semantic_pass() {
                                    Ok(pass) => {
                                        pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
                                        Ok(true)
                                    }
                                    Err(crate::durability::DurabilityError::RootNotReady) => {
                                        Ok(false)
                                    }
                                    Err(error) => Err(error),
                                }
                            })
                            .await
                            .map_err(|_| crate::durability::DurabilityError::RootTaskFailed)??;
                        assert!(
                            !acquired,
                            "scheduled ordinary pass overtook queued foreground"
                        );
                    }
                    let _ = returned.send(());
                    Ok::<(), crate::durability::DurabilityError>(())
                })
                .await
            }
        });
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
        // Observe that background yielded before allowing the foreground to run.
        let released = tokio::time::timeout_at(deadline, release).await?;
        background.await??;
        released?;
        root.wait_holder_turn(tokio::time::Instant::now(), deadline)
            .await;
        let value: i32 = tokio::time::timeout_at(
            deadline,
            root.try_issue_semantic_pass()?.run(|holder, _| {
                Box::pin(async move {
                    Ok(sqlx::query_scalar("SELECT 1")
                        .fetch_one(&mut **holder)
                        .await?)
                })
            }),
        )
        .await??;
        assert_eq!(value, 1);
        drop(ticket);
        drop(foreground);
        super::DurabilityRoot::with_background_holder(async {
            root.try_issue_semantic_pass()?
                .run(|_, _| Box::pin(async { Ok(()) }))
                .await
        })
        .await?;
        database.cleanup(&root.pool).await
    })
}

// GZVAC-1: the highscore job's own holder owner keeps the FIFO. A World-reset watcher that
// took a ticket while the holder was busy is served before the due job.
#[test]
fn highscore_job_does_not_overtake_a_waiting_reset_watcher() -> TestResult {
    use crate::durability::highscore_snapshot::job::HighscoreWorldJob;
    run_postgres_test(async {
        let (database, url) = migrated_database("highscore_job_fifo").await?;
        let root = ready_root(&url).await?;
        let held = root.try_issue_semantic_pass()?;
        // The watcher found the holder busy and took a FIFO ticket.
        let watcher =
            super::DurabilityRoot::with_holder_owner(async { root.holder_waiter() }).await;
        assert!(watcher.is_some(), "the watcher must hold a ticket");
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        // The holder is idle and the job is due: it must not take the holder first.
        let job =
            HighscoreWorldJob::holder_scope(async { root.try_issue_semantic_pass().map(drop) })
                .await;
        assert!(
            matches!(job, Err(crate::durability::DurabilityError::RootNotReady)),
            "the highscore job overtook the watcher's ticket: {job:?}"
        );
        drop(watcher);
        HighscoreWorldJob::holder_scope(async {
            root.try_issue_semantic_pass()?
                .run(|_, _| Box::pin(async { Ok(()) }))
                .await
        })
        .await?;
        database.cleanup(&root.pool).await
    })
}

#[test]
fn highscores_catalogue_reads_during_admission_write() -> TestResult {
    run_postgres_test(async {
        let (database, url) = migrated_database("catalogue_admission").await?;
        let root = ready_root(&url).await?;
        let mut writer = PgConnection::connect(&url).await?;
        let mut tx = writer.begin().await?;
        super::lock_admission_relations(&mut tx).await?;
        let result = root.read_highscores_world_catalogue().await;
        tx.rollback().await?;
        writer.close().await?;
        database.cleanup(&root.pool).await?;
        assert!(result?.is_empty());
        Ok(())
    })
}

pub(super) fn expired_join_deadline_case() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_expired_join_deadline").await?;
        let root = ready_root(&url).await?;
        let join_deadline = tokio::time::Instant::now();
        super::with_holder_deadline(join_deadline, async {
            let issued = root.try_issue_semantic_pass_by(join_deadline + Duration::from_secs(1))?;
            assert!(issued.deadline > join_deadline);
            issued.run(|_, _| Box::pin(async { Ok(()) })).await?;
            // The deadline has passed: an idle holder still serves, a busy one is refused.
            root.await_ready().await?;
            let held = root.issue_ready_semantic_pass().await?;
            assert!(matches!(
                root.await_ready().await,
                Err(crate::durability::DurabilityError::RootNotReady)
            ));
            assert!(matches!(
                root.issue_ready_semantic_pass().await,
                Err(crate::durability::DurabilityError::RootNotReady)
            ));
            drop(held);
            Ok::<(), crate::durability::DurabilityError>(())
        })
        .await?;
        eprintln!("HOLDER_PG expired_join_deadline");
        database.cleanup(&root.pool).await
    })
}

/// Run one semantic pass that proves the holder session still answers.
async fn ping_holder(
    root: &super::DurabilityRoot,
) -> Result<(), crate::durability::DurabilityError> {
    root.try_issue_semantic_pass()?
        .run(move |holder, _deadline| {
            Box::pin(async move {
                sqlx::query_scalar::<_, i32>("SELECT 1")
                    .fetch_one(&mut **holder)
                    .await?;
                Ok(())
            })
        })
        .await
}

// HOLDER1: an idle holder stays usable while its runtime cannot run the idle probe.
// A server-side idle-session limit closed it under CPU-bound PostgreSQL scenarios.
#[test]
fn idle_holder_survives_a_runtime_that_cannot_probe() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("idle_holder_starved").await?;
        let root = ready_root(&url).await?;
        ping_holder(&root).await?;
        // Longer than the former 30 s idle-session limit; blocks this current-thread runtime.
        std::thread::sleep(Duration::from_secs(35));
        let pinged = ping_holder(&root).await;
        database.cleanup(&root.pool).await?;
        assert!(pinged.is_ok(), "the idle holder was closed: {pinged:?}");
        Ok(())
    })
}

// HOLDER1: when a stalled runtime resumes, its overdue idle probe must not take the holder
// from the foreground pass that resumes with it (RootNotReady under shard load).
#[test]
fn stalled_runtime_resumes_with_the_holder_for_its_caller() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_stalled_probe").await?;
        let root = ready_root(&url).await?;
        ping_holder(&root).await?;
        // Longer than the probe interval; blocks this current-thread runtime.
        std::thread::sleep(Duration::from_secs(6));
        // The caller resumes on a timer first, as a scenario does, before its pass.
        tokio::time::sleep(Duration::from_millis(1)).await;
        let pinged = ping_holder(&root).await;
        database.cleanup(&root.pool).await?;
        assert!(
            pinged.is_ok(),
            "the resumed caller lost the holder: {pinged:?}"
        );
        Ok(())
    })
}

// HOLDER1: a caller under a no-holder-wait permit (a spell lane) can still bring up
// a fresh root; maintenance establishes the root's own holder and waits for no owner.
#[test]
fn maintenance_establishes_a_fresh_root_under_a_no_holder_wait_permit() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_no_wait_maintenance").await?;
        let root = super::DurabilityRoot::connect_test_runtime(&url)?;
        let no_wait = crate::durability::db::NoHolderWait::enter();
        let ready = root.maintain_ready_once().await;
        drop(no_wait);
        database.cleanup(&root.pool).await?;
        assert!(matches!(ready, Ok(true)), "{ready:?}");
        Ok(())
    })
}

async fn holder_setting(
    root: &super::DurabilityRoot,
    name: &'static str,
) -> Result<String, Box<dyn Error>> {
    let mut holder = root.try_acquire_ready()?;
    Ok(sqlx::query_scalar("SELECT pg_catalog.current_setting($1)")
        .bind(name)
        .fetch_one(&mut *holder)
        .await?)
}

// HOLDER1: TCP keepalive does not bound a lost client while sent data is unacknowledged;
// tcp_user_timeout bounds how long a lost holder keeps its slot fence.
#[test]
fn holder_session_bounds_unacknowledged_data() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_user_timeout").await?;
        let root = ready_root(&url).await?;
        let bound = holder_setting(&root, "tcp_user_timeout")
            .await
            .map_err(|error| error.to_string());
        database.cleanup(&root.pool).await?;
        assert_eq!(bound?, "30000");
        Ok(())
    })
}

// HOLDER1: a database or role default idle_session_timeout cannot close an idle holder.
#[test]
fn inherited_idle_session_timeout_cannot_close_an_idle_holder() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_inherited_idle").await?;
        let mut admin = PgConnection::connect(&url).await?;
        sqlx::raw_sql(
            "DO $$ BEGIN EXECUTE format('ALTER DATABASE %I SET idle_session_timeout = ''1s''',
             current_database()); END $$",
        )
        .execute(&mut admin)
        .await?;
        admin.close().await?;
        let root = ready_root(&url).await?;
        ping_holder(&root).await?;
        // Blocks this current-thread runtime, so the idle probe cannot run either.
        std::thread::sleep(Duration::from_millis(1500));
        let pinged = ping_holder(&root).await;
        database.cleanup(&root.pool).await?;
        assert!(pinged.is_ok(), "the idle holder was closed: {pinged:?}");
        Ok(())
    })
}

// HOLDER1: the COMMIT bound never outlasts a shorter transaction_timeout the caller set
// (the offline executor's own connection reaches this).
#[test]
fn blocked_commit_keeps_a_shorter_caller_transaction_bound() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_caller_bound").await?;
        let mut blocker = PgConnection::connect(&url).await?;
        sqlx::raw_sql(
            "CREATE TABLE holder_commit_probe (id integer PRIMARY KEY);
             CREATE FUNCTION holder_commit_wait() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN PERFORM pg_advisory_xact_lock(3); RETURN NEW; END $$;
             CREATE CONSTRAINT TRIGGER holder_commit_wait AFTER INSERT ON holder_commit_probe
             DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION holder_commit_wait();
             SELECT pg_advisory_lock(3);",
        )
        .execute(&mut blocker)
        .await?;
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await?;
        let mut caller = pool.acquire().await?;
        sqlx::query("SET transaction_timeout = '500ms'")
            .execute(&mut *caller)
            .await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *caller)
            .await?;
        let started = std::time::Instant::now();
        let deadline = tokio::time::Instant::now() + Duration::from_millis(1500);
        let commit = async {
            let mut tx = super::begin_transaction(&mut caller, deadline, None).await?;
            sqlx::query("INSERT INTO holder_commit_probe VALUES (1)")
                .execute(&mut *tx)
                .await?;
            super::commit_holder_transaction(tx, deadline)
                .await
                .map_err(crate::durability::DurabilityError::from)
        };
        let (_, ended) = tokio::join!(commit, async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            loop {
                let open = sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS (SELECT FROM pg_stat_activity WHERE pid = $1
                     AND state IN ('active', 'idle in transaction'))",
                )
                .bind(pid)
                .fetch_one(&mut blocker)
                .await?;
                if !open {
                    return Ok::<_, sqlx::Error>(started.elapsed());
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        let ended = ended?;
        blocker.close().await?;
        drop(caller);
        database.cleanup(&pool).await?;
        assert!(
            ended < Duration::from_millis(800),
            "the COMMIT ran {ended:?}"
        );
        Ok(())
    })
}

#[test]
fn blocked_commit_ends_within_the_pass_deadline() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_pass_bound").await?;
        let mut blocker = PgConnection::connect(&url).await?;
        sqlx::raw_sql(
            "CREATE TABLE holder_commit_probe (id integer PRIMARY KEY);
             CREATE FUNCTION holder_commit_wait() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN PERFORM pg_advisory_xact_lock(3); RETURN NEW; END $$;
             CREATE CONSTRAINT TRIGGER holder_commit_wait AFTER INSERT ON holder_commit_probe
             DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION holder_commit_wait();
             SELECT pg_advisory_lock(3);",
        )
        .execute(&mut blocker)
        .await?;
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&url)
            .await?;
        let mut caller = pool.acquire().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *caller)
            .await?;
        let started = std::time::Instant::now();
        let deadline = tokio::time::Instant::now() + Duration::from_millis(1000);
        let commit = async {
            let mut tx = super::begin_transaction(&mut caller, deadline, None).await?;
            sqlx::query("INSERT INTO holder_commit_probe VALUES (1)")
                .execute(&mut *tx)
                .await?;
            super::commit_holder_transaction(tx, deadline)
                .await
                .map_err(crate::durability::DurabilityError::from)
        };
        let (_, ended) = tokio::join!(commit, async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            loop {
                let open = sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS (SELECT FROM pg_stat_activity WHERE pid = $1
                     AND state IN ('active', 'idle in transaction'))",
                )
                .bind(pid)
                .fetch_one(&mut blocker)
                .await?;
                if !open {
                    return Ok::<_, sqlx::Error>(started.elapsed());
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        let ended = ended?;
        blocker.close().await?;
        drop(caller);
        database.cleanup(&pool).await?;
        assert!(
            ended < Duration::from_millis(1150),
            "the COMMIT ran {ended:?}"
        );
        Ok(())
    })
}

/// Read one number on a read connection, in the transaction every pooled read opens.
async fn pooled_number(
    root: &super::DurabilityRoot,
    sql: &'static str,
) -> Result<i64, crate::durability::DurabilityError> {
    root.run_pooled_read(&mut (), move |connection, deadline, ()| {
        Box::pin(async move {
            let mut tx = super::begin_observation_transaction(connection, deadline).await?;
            let value = sqlx::query_scalar(sql).fetch_one(&mut *tx).await?;
            super::commit_semantic_read(tx, deadline).await?;
            Ok(value)
        })
    })
    .await
}

#[test]
fn pooled_reads_run_beside_a_held_holder_and_cannot_write() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("read_pool_parallel").await?;
        let root = ready_root(&url).await?.with_test_read_connections(2);
        let holder = root.try_acquire_ready()?;
        // Both reads are open at the same moment while the only write connection is taken.
        let (first, second) = tokio::join!(
            pooled_number(&root, "SELECT 1::bigint FROM pg_sleep(0.2)"),
            pooled_number(&root, "SELECT 2::bigint FROM pg_sleep(0.2)"),
        );
        assert_eq!((first?, second?), (1, 2));
        assert_eq!(root.read_pool()?.ok_or("read pool")?.size(), 2);
        drop(holder);

        // A transaction opened without a mode of its own is read-only too.
        let refused = root
            .run_pooled_read(&mut (), |connection, _, ()| {
                Box::pin(async move {
                    let written = sqlx::query("CREATE TABLE read_pool_probe (id integer)")
                        .execute(&mut **connection)
                        .await;
                    Ok(matches!(
                        &written,
                        Err(sqlx::Error::Database(error))
                            if error.code().as_deref() == Some("25006")
                    ))
                })
            })
            .await?;
        assert!(refused, "a read connection accepted a write");
        eprintln!("HOLDER_PG pooled_reads_beside_holder");
        root.close_test_pools().await;
        database.cleanup(&root.pool).await
    })
}

// A command that read on a read connection repeats after a refused holder, but a finished
// read never vouches for an earlier holder pass that ended without a read commit.
#[test]
fn a_pooled_read_counts_as_one_completed_read_of_the_attempt() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("read_pool_attempt").await?;
        let root = ready_root(&url).await?.with_test_read_connections(1);
        let read_then_refused = super::track_holder_use(async {
            pooled_number(&root, "SELECT 1::bigint").await?;
            super::note_refused_checkout_for_test();
            Ok::<_, crate::durability::DurabilityError>(super::checkout_refusal_ended_attempt(
                false,
            ))
        })
        .await?;
        assert!(read_then_refused.is_some(), "a completed read may repeat");

        let unproven_pass_then_read = super::track_holder_use(async {
            root.try_issue_semantic_pass()?
                .run(|_, _| Box::pin(async { Ok(()) }))
                .await?;
            pooled_number(&root, "SELECT 1::bigint").await?;
            super::note_refused_checkout_for_test();
            Ok::<_, crate::durability::DurabilityError>(super::checkout_refusal_ended_attempt(
                false,
            ))
        })
        .await?;
        let fields = super::track_holder_use(async {
            pooled_number(&root, "SELECT 1::bigint").await?;
            let read = super::holder_use_fields();
            root.try_issue_semantic_pass()?
                .run(|_, _| Box::pin(async { Ok(()) }))
                .await?;
            Ok::<_, crate::durability::DurabilityError>((read, super::holder_use_fields()))
        })
        .await?;
        let read = fields.0.ok_or("a tracked attempt has no fields")?;
        assert!(read.ends_with("unproven=none"), "{read}");
        let unproven = fields.1.ok_or("a tracked attempt has no fields")?;
        assert!(
            unproven.starts_with("passes=2 commits=1 read_commits=1 "),
            "{unproven}"
        );
        assert!(!unproven.ends_with("unproven=none"), "{unproven}");
        assert!(
            unproven_pass_then_read.is_none(),
            "the read must not hide the unproven holder pass"
        );
        eprintln!("HOLDER_PG pooled_read_counts_as_read");
        root.close_test_pools().await;
        database.cleanup(&root.pool).await
    })
}

/// The Channel's task computes creature turns between two polls of a read it asked for. The
/// one holder must not stand idle for it.
#[test]
fn a_read_returns_the_holder_while_its_caller_is_busy() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("read_as_task").await?;
        let root = ready_root(&url).await?;
        let mut caller = Box::pin(super::track_holder_use(async {
            root.try_issue_semantic_pass()?
                .run_read_as_task(|holder, deadline| {
                    Box::pin(async move {
                        let mut tx = super::begin_semantic_transaction(holder, deadline).await?;
                        for _ in 0..3 {
                            sqlx::query("SELECT 1").execute(&mut *tx).await?;
                        }
                        super::commit_semantic_read(tx, deadline).await
                    })
                })
                .await?;
            super::note_refused_checkout_for_test();
            Ok::<_, crate::durability::DurabilityError>(super::checkout_refusal_ended_attempt(
                false,
            ))
        }));
        let started = std::future::poll_fn(|cx| {
            std::task::Poll::Ready(caller.as_mut().poll(cx).is_pending())
        })
        .await;
        assert!(started, "the read cannot end in its caller's first turn");
        assert!(!root.is_ready(), "the read has the holder");

        // The caller is not polled here, as while it computes.
        let returned = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let returned = root.holder_return_notification();
                if root.is_ready() {
                    break;
                }
                returned.await;
            }
        })
        .await;
        assert!(returned.is_ok(), "the holder waited for a busy caller");
        assert!(
            caller.await?.is_some(),
            "an attempt that only read may repeat after a refusal"
        );
        eprintln!("HOLDER_PG read_as_task");
        database.cleanup(&root.pool).await
    })
}

/// The House entry cases lose the connection inside a read. Its own task must still see that.
#[test]
fn a_read_as_its_own_task_meets_the_callers_commit_faults() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("read_as_task_faults").await?;
        let root = ready_root(&url).await?;
        let read = async || {
            root.try_issue_semantic_pass()?
                .run_read_as_task(|holder, deadline| {
                    Box::pin(async move {
                        let tx = super::begin_semantic_transaction(holder, deadline).await?;
                        super::commit_semantic_read(tx, deadline).await
                    })
                })
                .await
        };
        let armed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let lost = super::with_commit_transport_loss(std::sync::Arc::clone(&armed), read()).await;
        assert!(
            lost.is_err(),
            "the read ended although its connection was lost"
        );
        assert!(!armed.load(std::sync::atomic::Ordering::Acquire));
        root.maintain_ready_once().await?;
        let (stalled, reached) = super::with_stalled_commit_response(read()).await;
        assert!(stalled.is_err());
        assert!(reached, "the caller does not learn that its read stalled");
        root.maintain_ready_once().await?;
        read().await?;
        eprintln!("HOLDER_PG read_as_task_faults");
        database.cleanup(&root.pool).await
    })
}

// Design 4.3: a write whose answer was lost may have committed. A read on another connection
// must not show the state before it, so reads stop until the holder is replaced.
#[test]
fn an_unknown_commit_stops_pooled_reads_until_the_holder_is_replaced() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("read_pool_unknown").await?;
        let root = ready_root(&url).await?.with_test_read_connections(1);
        assert_eq!(pooled_number(&root, "SELECT 1::bigint").await?, 1);
        let pass = root.try_issue_semantic_pass()?;
        let (committed, stalled) =
            super::with_stalled_commit_response(pass.run(move |holder, deadline| {
                Box::pin(async move {
                    let tx = super::begin_semantic_transaction(holder, deadline).await?;
                    super::commit_semantic_transaction(tx, deadline).await
                })
            }))
            .await;
        assert!(stalled, "the pass must reach the stalled COMMIT");
        assert!(matches!(
            committed,
            Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
        ));
        // Nothing awaited since the pass ended, so the replacement cannot have run yet.
        let read = pooled_number(&root, "SELECT 1::bigint").await;
        assert!(
            matches!(read, Err(crate::durability::DurabilityError::HolderBusy(_))),
            "{read:?}"
        );
        assert!(root.maintain_ready_once().await?);
        assert_eq!(pooled_number(&root, "SELECT 1::bigint").await?, 1);
        eprintln!("HOLDER_PG pooled_reads_after_unknown_commit");
        root.close_test_pools().await;
        database.cleanup(&root.pool).await
    })
}

#[test]
fn deadline_wrappers_keep_the_operation_off_the_callers_stack() {
    async fn large() -> u8 {
        let state = [1_u8; 256 * 1024];
        tokio::task::yield_now().await;
        state[state.len() - 1]
    }
    assert!(std::mem::size_of_val(&large()) >= 256 * 1024);
    let deadline = tokio::time::Instant::now();
    let nested = super::outside_holder_deadline(super::with_pass_issuance_deadline(
        deadline,
        super::with_holder_deadline(
            deadline,
            super::fresh_pass_issuance_deadline(deadline, super::observe_refused_checkout(large())),
        ),
    ));
    let bytes = std::mem::size_of_val(&nested);
    assert!(bytes < 1024, "nested wrappers hold {bytes} bytes");
}

#[test]
fn a_refused_attempt_repeats_only_after_completed_reads() {
    let used = |acquired, commits, read_commits| super::HolderUse {
        acquired,
        commits,
        read_commits,
        refused_last: true,
        ..Default::default()
    };
    assert!(used(0, 0, 0).only_read());
    assert!(used(2, 2, 2).only_read());
    // A pass without a commit (an error or a rollback) is not proof of a read.
    assert!(!used(1, 0, 0).only_read());
    // One of the commits was a write.
    assert!(!used(2, 2, 1).only_read());
    // One pass committed a read and then a write.
    assert!(!used(1, 2, 1).only_read());
}

/// A statement the database refused before any commit leaves the attempt repeatable; the same
/// refusal after a write does not.
#[test]
fn a_refused_statement_ends_the_attempt_like_a_refused_checkout() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_refused_statement").await?;
        let root = ready_root(&url).await?;
        for (wrote, late) in [(false, false), (true, false), (false, true), (true, true)] {
            let refusal = super::track_holder_use(async {
                let refused = root
                    .issue_semantic_pass_in_turn()
                    .await?
                    .run(move |holder, deadline| {
                        Box::pin(async move {
                            if wrote {
                                let tx =
                                    super::begin_semantic_transaction(holder, deadline).await?;
                                super::commit_semantic_transaction(tx, deadline).await?;
                            }
                            let mut tx =
                                super::begin_semantic_transaction(holder, deadline).await?;
                            if late {
                                return Err(
                                    crate::durability::DurabilityError::RootPassDeadlineExceeded,
                                );
                            }
                            sqlx::query(
                                "DO $$ BEGIN RAISE EXCEPTION USING ERRCODE = '55P03'; END $$",
                            )
                            .execute(&mut *tx)
                            .await?;
                            Ok(())
                        })
                    })
                    .await;
                assert!(matches!(
                    refused,
                    Err(crate::durability::DurabilityError::Database(
                        crate::durability::SqlxFailureClass::RetryableStatement
                    ) | crate::durability::DurabilityError::RootPassDeadlineExceeded)
                ));
                Ok::<_, crate::durability::DurabilityError>(super::checkout_refusal_ended_attempt(
                    false,
                ))
            })
            .await?;
            assert_eq!(refusal.is_some(), !wrote);
        }
        root.close_test_pools().await;
        database.cleanup(&root.pool).await
    })
}

/// A command of several passes whose first one wrote is not repeated, so its next pass waits like
/// a payment. A command that only read is repeated by its owner and keeps the short turn.
#[test]
fn a_command_that_wrote_waits_longer_for_its_next_pass() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("holder_turn_after_write").await?;
        let root = ready_root(&url).await?;
        let busy = std::time::Duration::from_millis(600);
        for wrote in [true, false] {
            let next = super::track_holder_use(async {
                root.issue_semantic_pass_in_turn()
                    .await?
                    .run(move |holder, deadline| {
                        Box::pin(async move {
                            let tx = super::begin_semantic_transaction(holder, deadline).await?;
                            if wrote {
                                super::commit_semantic_transaction(tx, deadline).await
                            } else {
                                super::commit_semantic_read(tx, deadline).await
                            }
                        })
                    })
                    .await?;
                // Another owner takes the holder between the two passes of this command.
                let other = tokio::spawn({
                    let root = root.clone();
                    async move { hold_holder(&root, busy).await }
                });
                while !root.holder_contended() && !other.is_finished() {
                    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                }
                let next = root.issue_semantic_pass_in_turn().await.map(drop);
                other
                    .await
                    .map_err(|_| crate::durability::DurabilityError::RootTaskFailed)??;
                Ok::<_, crate::durability::DurabilityError>(next)
            })
            .await?;
            if wrote {
                assert!(next.is_ok(), "the second pass was refused: {next:?}");
            } else {
                assert!(
                    next.is_err_and(|error| error.is_holder_unavailable()),
                    "an owner that only read is refused after its short turn"
                );
            }
            // Dropping an issued pass can retire its connection.
            assert!(root.maintain_ready_once().await?);
        }
        root.close_test_pools().await;
        database.cleanup(&root.pool).await
    })
}
