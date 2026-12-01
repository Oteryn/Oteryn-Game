//! Durable value checks for scenarios using an isolated, per-test database.

use super::{Harness, TestResult};
use sqlx::PgPool;
use std::future::Future;
use std::time::{Duration, Instant};

// Encode the coverage binding in the libtest name, under the real test mount.
macro_rules! value_case {
    ($binding:ident, $id:literal, $command:path, $case:ident, $body:block) => {
        mod $binding {
            use super::*;

            const _: () = assert!($command == $id);

            #[test]
            fn $case() -> $crate::gameplay_transport::monk_save::postgres_tests::TestResult {
                $crate::gameplay_transport::monk_save::postgres_tests::antidup::run_case(
                    stringify!($case),
                    || $body,
                )
            }
        }
    };
}
pub(super) use value_case;

pub(super) fn run_case(
    name: &str,
    scenario: impl FnOnce() -> TestResult + Send + 'static,
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = Instant::now();
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "anti-duplication scenario thread panicked")??;
    eprintln!(
        "ANTIDUP_EXECUTED case={name} ms={}",
        started.elapsed().as_millis()
    );
    Ok(())
}

// Read one MVCC snapshot. The fixture database is isolated, so this includes
// both sides of transfers, even when ownership changes or goods lie on the map.
// The central instance table spans inventory, depot, mail and Store inboxes,
// escrow, equipment, houses, nested containers and ground.
pub(super) async fn totals(pool: &PgPool) -> TestResult<serde_json::Value> {
    let snapshot: serde_json::Value = sqlx::query_scalar(include_str!("antidup_totals.sql"))
        .fetch_one(pool)
        .await?;
    assert!(
        snapshot["duplicate_custody"].is_null(),
        "item instance is held in multiple persisted locations: {}",
        snapshot["duplicate_custody"],
    );
    Ok(snapshot)
}

pub(super) async fn unchanged_after(
    pool: &PgPool,
    expected: &serde_json::Value,
    reconnect: impl Future<Output = TestResult>,
) -> TestResult {
    reconnect.await?;
    assert_eq!(
        &totals(pool).await?,
        expected,
        "reconnect changed durable value"
    );
    Ok(())
}

/// Poll the actual serving future while holding a write-conflicting PostgreSQL
/// lock. A backend blocked on our transaction proves the command reached the
/// write boundary. Drop the serving future, then terminate that backend before
/// releasing the lock. Dropping an SQLx future alone can leave its SQL running.
pub(super) async fn interrupt<T>(
    pool: &PgPool,
    lock: &'static str,
    command: impl Future<Output = T>,
) -> TestResult {
    let mut blocker = pool.begin().await?;
    sqlx::query(lock).execute(&mut *blocker).await?;
    let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;

    let pid = wait_for_blocked_writer(pool, blocker_pid, command).await?;

    let terminated: bool = sqlx::query_scalar("SELECT pg_terminate_backend($1, 5000)")
        .bind(pid)
        .fetch_one(&mut *blocker)
        .await?;
    assert!(terminated, "blocked durable backend did not terminate");
    blocker.rollback().await?;
    Ok(())
}

pub(super) async fn relogin(
    h: &Harness,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult<crate::foundation::GameSessionId> {
    relogin_character(&h.pool, &h.root, admitted, super::id(41), super::id(110)).await
}

pub(super) async fn relogin_character(
    pool: &PgPool,
    root: &crate::durability::DurabilityRoot,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    character: [u8; 16],
    successor: [u8; 16],
) -> TestResult<crate::foundation::GameSessionId> {
    use crate::durability::fresh_admission::{ExpiredLossReleaseV1, FreshAdmissionStore};

    root.await_ready().await?;
    let controller = admitted.controller.ok_or("scenario controller")?;
    let released = FreshAdmissionStore::from_root(root.clone())
        .release_logout_session(
            admitted.game_session_id,
            &crate::gameplay_transport::canonical_uuid(&controller.account_id),
            controller.transport,
        )
        .await?;
    assert!(matches!(released, ExpiredLossReleaseV1::Released { .. }));
    let (successor, _) = super::full_world_support::relogin_from(
        pool,
        root,
        character,
        controller.account_id,
        successor,
        None,
    )
    .await?;
    assert_ne!(successor, admitted.game_session_id);
    Ok(successor)
}

async fn wait_for_blocked_writer<T>(
    pool: &PgPool,
    blocker_pid: i32,
    command: impl Future<Output = T>,
) -> TestResult<i32> {
    let mut command = Box::pin(command);
    tokio::select! {
        _ = &mut command => Err("command finished before reaching the blocked durable write".into()),
        result = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let waiter: Option<i32> = sqlx::query_scalar(
                    "SELECT pid FROM pg_stat_activity WHERE datname=current_database() \
                     AND $1=ANY(pg_blocking_pids(pid))",
                )
                .bind(blocker_pid)
                .fetch_optional(pool)
                .await?;
                if let Some(pid) = waiter {
                    return Ok::<_, sqlx::Error>(pid);
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }) => Ok(result??),
    }
}

/// Prepare the contender against empty Account and Character claims before
/// admitting the incumbent. The commit will use these original predecessors.
pub(super) async fn prepare_contender(
    pool: &PgPool,
    character: [u8; 16],
    account: [u8; 16],
) -> TestResult<crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1> {
    use super::fixture::debug;
    use crate::foundation::{AuthenticatedTransportRefV1, CharacterId, GameSessionId};
    use crate::gameplay_transport::canonical_uuid;

    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(pool)
        .await?;
    let account = canonical_uuid(&account);
    let source = super::fresh_fixture::fresh::Source::appearance_observer(
        now,
        account.clone(),
        CharacterId::decode(&character).map_err(debug)?,
    )?;
    source.request_with_nonce(
        GameSessionId::decode(&super::id(111)).map_err(debug)?,
        AuthenticatedTransportRefV1::decode(&super::id(112)).map_err(debug)?,
        Some((&account, &canonical_uuid(&character))),
        now,
        Some([91; 32]),
    )
}

pub(super) async fn prepare_session_contender(
    h: &Harness,
    competing: bool,
) -> TestResult<Option<crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1>>
{
    if competing {
        Ok(Some(
            prepare_contender(&h.pool, super::id(41), super::id(40)).await?,
        ))
    } else {
        Ok(None)
    }
}

pub(super) async fn with_competing_session<T>(
    pool: &PgPool,
    request: &crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
    lock: &'static str,
    command: impl Future<Output = TestResult<T>>,
) -> TestResult<T> {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::durability::{MAX_ADMISSION_GUARD_BYTES, MAX_FRESH_OPERATION_BYTES};
    use crate::foundation::fresh_admission_durability::FreshAdmissionDurableOutcomeV1;
    use sqlx::ConnectOptions;

    let contender = FreshAdmissionStore::connect_runtime(
        pool.connect_options().to_url_lossy().as_str(),
        MAX_FRESH_OPERATION_BYTES,
        MAX_ADMISSION_GUARD_BYTES,
    )
    .await?;
    let mut blocker = pool.begin().await?;
    sqlx::query(lock).execute(&mut *blocker).await?;
    let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;

    // Begin the independent commit only when the value writer is in flight.
    // Release the lock alongside it so neither decision is awaited first.
    let mut command = Box::pin(command);
    wait_for_blocked_writer(pool, blocker_pid, &mut command).await?;
    let (outcome, unlocked, result) =
        tokio::join!(contender.commit(request), blocker.rollback(), command);
    unlocked?;
    assert_eq!(outcome?, FreshAdmissionDurableOutcomeV1::RejectedIncumbent);
    result
}
