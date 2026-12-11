// NODEBOOT-1: a step that found the single holder busy retries when the holder is returned.

/// Run one semantic pass that keeps the holder for `hold`.
async fn hold_holder(root: &super::DurabilityRoot, hold: std::time::Duration) -> Result<(), crate::durability::DurabilityError> {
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
    run_postgres_test(async {
        let (database, url) = migrated_database("dropped_raw_holder").await?;
        let root = ready_root(&url).await?;
        let mut holder = root.try_acquire_ready()?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *holder)
            .await?;
        let mut admin = PgConnection::connect(&url).await?;
        let killed: bool = sqlx::query_scalar("SELECT pg_terminate_backend($1, 1000)")
            .bind(pid)
            .fetch_one(&mut admin)
            .await?;
        assert!(killed, "the checked-out backend must be gone");
        drop(admin);

        // Model cancellation of the raw holder owner before an explicit return
        // or readiness request. The ordinary node pump is absent in this test.
        drop(holder);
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
        assert!(recovered.is_ok(), "bounded cleanup left the raw holder pool empty");
        Ok(())
    })
}

#[test]
fn idle_predecessor_does_not_delay_holder_replacement() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run_postgres_test(async {
                let (database, url) = migrated_database("idle_previous_holder").await?;
                let root = super::DurabilityRoot::connect_test_runtime(&url)?;
                let mut predecessor = PgConnection::connect(&url).await?;
                let backend = super::holder_backend(&mut predecessor)
                    .await?
                    .ok_or("missing idle predecessor identity")?;
                *root.maintenance.lock().await = Some(backend);

                let recovered = root.maintain_ready_once().await;
                let published = root.is_ready();
                let still_connected = super::holder_backend(&mut predecessor).await;
                drop(predecessor);
                database.cleanup(&root.pool).await?;

                assert!(
                    matches!(recovered, Ok(true)) && published,
                    "idle predecessor prevented publication: {recovered:?}"
                );
                assert_eq!(still_connected?, Some(backend));
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "idle predecessor test thread panicked")?
        .map_err(Into::into)
}

#[test]
fn retired_raw_checkout_does_not_expose_its_locks_to_the_next_pass() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run_postgres_test(retired_raw_checkout_lock_case()).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "retired holder test thread panicked")?
        .map_err(Into::into)
}

async fn retired_raw_checkout_lock_case() -> TestResult {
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
    sqlx::query("SET LOCAL client_connection_check_interval = 0")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT pg_advisory_xact_lock(1)")
        .execute(&mut *tx)
        .await?;
    let mut blocked = Box::pin(sqlx::query("SELECT pg_advisory_xact_lock(2)").execute(&mut *tx));
    tokio::select! {
        result = &mut blocked => return Err(format!("raw query finished early: {result:?}").into()),
        observed = tokio::time::timeout(super::ROOT_RECOVERY_WINDOW, async {
            loop {
                if sqlx::query_scalar::<_, bool>("SELECT cardinality(pg_blocking_pids($1)) > 0")
                    .bind(pid)
                    .fetch_one(&mut blocker)
                    .await?
                {
                    return Ok::<_, sqlx::Error>(());
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }) => observed??,
    }
    drop(blocked);
    drop(tx);
    // Let local retirement finish before maintenance can terminate the backend.
    let maintenance = root.maintenance.lock().await;
    let retired = root.holder_return_notification();
    drop(holder);
    // The raw drop first lets SQLx try its ping, which queues behind the blocked statement.
    tokio::time::timeout(
        super::ROOT_RECOVERY_WINDOW + super::DB_PASS_DEADLINE,
        retired,
    )
    .await?;
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT cardinality(pg_blocking_pids($1)) > 0")
            .bind(pid)
            .fetch_one(&mut blocker)
            .await?,
        "the predecessor must still be blocked after local pool retirement"
    );
    drop(maintenance);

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
    // Keep the blocker connected so recovery has to clear the retired holder's
    // transaction before the next pass can take its lock.
    let next_pass = if recovered.is_ok() {
        Some(
            root.try_issue_semantic_pass()?
                .run(|holder, _| {
                    Box::pin(async move {
                        sqlx::query("SELECT pg_advisory_xact_lock(1)")
                            .execute(&mut **holder)
                            .await?;
                        Ok(())
                    })
                })
                .await,
        )
    } else {
        None
    };
    blocker.close().await?;
    database.cleanup(&root.pool).await?;
    assert!(
        matches!(next_pass, Some(Ok(()))),
        "the next pass must succeed after recovery: {next_pass:?}"
    );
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
                        | crate::durability::SqlxFailureClass::Database(None)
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
        root.try_issue_semantic_pass()?.run(|_holder, _| Box::pin(async { Ok(()) })).await?;
        root.try_acquire_ready()?.close().await?;
        assert!(!root.is_ready());
        assert!(matches!(root.try_issue_semantic_pass(),
            Err(crate::durability::DurabilityError::RootNotReady)));
        let value: i32 = root.issue_ready_semantic_pass().await?.run(|holder, _| {
            Box::pin(async move { Ok(sqlx::query_scalar("SELECT 1").fetch_one(&mut **holder).await?) })
        }).await?;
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
        let started = std::time::Instant::now();
        let release = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            drop(holder);
        });
        let pass = root.issue_ready_semantic_pass().await?;
        assert!(started.elapsed() >= std::time::Duration::from_millis(100));
        let value: i32 = pass.run(|holder, _| Box::pin(async move {
            Ok(sqlx::query_scalar("SELECT 1").fetch_one(&mut **holder).await?)
        })).await?;
        assert_eq!(value, 1);
        release.await?;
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
        ).await?;
        let error = result.err().ok_or("busy root was admitted past its budget")?;
        assert!(matches!(error, crate::durability::DurabilityError::RootNotReady), "{error:?}");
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
        }).await;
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
        let value: i32 = root.try_issue_semantic_pass()?.run(|holder, _| {
            Box::pin(async move {
                Ok(sqlx::query_scalar("SELECT 1").fetch_one(&mut **holder).await?)
            })
        }).await?;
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
            async move { root.holder_waiter_by(deadline + super::ROOT_RECOVERY_WINDOW) }
        });
        let ticket = ticket.await?.ok_or("waiting owner's ticket")?;
        assert!(root.pool.num_idle() > 0);
        assert!(matches!(
            root.try_issue_semantic_pass(),
            Err(crate::durability::DurabilityError::RootNotReady)
        ));
        assert!(
            matches!(
                root.try_issue_background_semantic_pass(),
                Err(crate::durability::DurabilityError::RootNotReady)
            ),
            "tickets keep priority before the fairness window expires"
        );
        tokio::time::timeout_at(deadline, async {
            while !root.background_holder_ready() {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .map_err(|_| "background never became eligible while the FIFO ticket was live")?;
        assert!(matches!(
            root.try_issue_semantic_pass(),
            Err(crate::durability::DurabilityError::RootNotReady)
        ));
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
        assert!(
            matches!(
                root.try_issue_semantic_pass(),
                Err(crate::durability::DurabilityError::RootNotReady)
            ),
            "background service must preserve the waiting ticket"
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
                        let acquired = root.spawn_task(async move {
                            match root_in.try_issue_semantic_pass() {
                                Ok(pass) => {
                                    pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
                                    Ok(true)
                                }
                                Err(crate::durability::DurabilityError::RootNotReady) => Ok(false),
                                Err(error) => Err(error),
                            }
                        }).await.map_err(|_| crate::durability::DurabilityError::RootTaskFailed)??;
                        assert!(!acquired, "scheduled ordinary pass overtook queued foreground");
                    }
                    let _ = returned.send(());
                    Ok::<(), crate::durability::DurabilityError>(())
                }).await
            }
        });
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(1);
        // Observe that background yielded before allowing the foreground to run.
        let released = tokio::time::timeout_at(deadline, release).await?;
        background.await??;
        released?;
        root.wait_holder_turn(tokio::time::Instant::now(), deadline).await;
        let value: i32 = tokio::time::timeout_at(deadline,
            root.try_issue_semantic_pass()?.run(|holder, _| Box::pin(async move {
                Ok(sqlx::query_scalar("SELECT 1").fetch_one(&mut **holder).await?)
            }))
        ).await??;
        assert_eq!(value, 1);
        drop(ticket);
        drop(foreground);
        super::DurabilityRoot::with_background_holder(async {
            root.try_issue_semantic_pass()?.run(|_, _| Box::pin(async { Ok(()) })).await
        }).await?;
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
        let watcher = super::DurabilityRoot::with_holder_owner(async { root.holder_waiter() }).await;
        assert!(watcher.is_some(), "the watcher must hold a ticket");
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        // The holder is idle and the job is due: it must not take the holder first.
        let job = HighscoreWorldJob::holder_scope(async { root.try_issue_semantic_pass().map(drop) }).await;
        assert!(
            matches!(job, Err(crate::durability::DurabilityError::RootNotReady)),
            "the highscore job overtook the watcher's ticket: {job:?}"
        );
        drop(watcher);
        HighscoreWorldJob::holder_scope(async {
            root.try_issue_semantic_pass()?.run(|_, _| Box::pin(async { Ok(()) })).await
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
