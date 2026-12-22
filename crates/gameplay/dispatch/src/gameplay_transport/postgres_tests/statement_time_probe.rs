//! Prints what one statement on the durability holder costs and why. It asserts no time.
//!
//! sqlx does not report cache hits or evictions, so the probe provokes both: it repeats a
//! statement that stays cached, then the same statement after enough others to push it out.
use super::TestResult;
use super::fixture::Harness;
use super::kill_reward_e2e_fixtures::scenario_thread::run_async as run;
use crate::durability::{DurabilityError, DurabilityRoot, begin_holder_transaction};
use sqlx::{Connection, PgConnection};
use std::time::{Duration, Instant};

const ROUNDS: usize = 20;
/// More texts than the holder's statement cache holds (100).
const OTHER_STATEMENTS: usize = 101;
const READ: &str = "SELECT count(*) FROM game_character_roots r \
     JOIN game_character_creation_receipts c USING (character_id)";

#[derive(Clone, Copy, Debug)]
enum Probe {
    /// One round trip with a cached plan.
    SelectOne,
    /// BEGIN and COMMIT with nothing between: no transaction id, no log flush.
    EmptyTransaction,
    /// The transaction start every pass uses; it reads the `pg_settings` view.
    PassStart,
    /// The same timeout read without the view.
    CurrentSetting,
    PgSettings,
    CachedRead,
    /// The same read, parsed and planned again each time.
    UncachedRead,
    /// COMMIT alone after a row lock, which assigns a transaction id.
    CommitAfterRowLock,
    /// COMMIT alone after the same read without the lock.
    CommitAfterRead,
}

#[test]
fn statement_time_on_the_holder_is_printed_postgres() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "statement_time", true, false).await?;
        let result: TestResult = async {
            let settings: Vec<(String, String)> = sqlx::query_as(
                "SELECT name, setting FROM pg_catalog.pg_settings WHERE name IN \
                 ('fsync','jit','plan_cache_mode','server_version_num','shared_buffers','ssl', \
                  'synchronous_commit','wal_sync_method') ORDER BY name",
            )
            .fetch_all(&h.pool)
            .await?;
            let settings: Vec<_> = settings
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect();
            eprintln!("PG_EXECUTED statement_time {}", settings.join(" "));
            for probe in [
                Probe::SelectOne,
                Probe::EmptyTransaction,
                Probe::PassStart,
                Probe::CurrentSetting,
                Probe::PgSettings,
                Probe::CachedRead,
                Probe::UncachedRead,
                Probe::CommitAfterRowLock,
                Probe::CommitAfterRead,
            ] {
                print(&format!("{probe:?}"), measure(&h.root, probe).await?);
            }
            let (evicted, cached, prepared) = after_eviction(&h.root).await?;
            print("ReadAfterEviction", vec![evicted]);
            print("ReadAfterThat", vec![cached]);
            eprintln!("statement_time prepared_statements_on_holder={prepared}");
            assert!(prepared > 0, "the holder caches prepared statements");
            Ok(())
        }
        .await;
        let cleanup = h.cleanup().await;
        result?;
        cleanup
    })
}

fn print(name: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    let at = |part: usize| times.get(times.len() * part / 100).map_or(0, Duration::as_micros);
    eprintln!(
        "statement_time probe={name} rounds={} min_us={} p50_us={} p90_us={} max_us={}",
        times.len(),
        at(0),
        at(50),
        at(90),
        times.last().map_or(0, Duration::as_micros)
    );
}

/// One pass per probe, so that each keeps its own deadline. The first round is a warm-up.
async fn measure(root: &DurabilityRoot, probe: Probe) -> TestResult<Vec<Duration>> {
    let times = crate::gameplay_transport::fixture_checkout(root.checkout_semantic_pass())?
        .run(move |holder, deadline| {
            Box::pin(async move {
                let mut times = Vec::with_capacity(ROUNDS);
                for round in 0..=ROUNDS {
                    let time = once(holder, deadline, probe).await?;
                    if round > 0 {
                        times.push(time);
                    }
                }
                Ok(times)
            })
        })
        .await?;
    Ok(times)
}

async fn once(
    holder: &mut PgConnection,
    deadline: tokio::time::Instant,
    probe: Probe,
) -> Result<Duration, DurabilityError> {
    let mut started = Instant::now();
    let elapsed = match probe {
        Probe::SelectOne => {
            sqlx::query("SELECT 1").execute(&mut *holder).await?;
            started.elapsed()
        }
        Probe::EmptyTransaction => {
            holder.begin().await?.commit().await?;
            started.elapsed()
        }
        Probe::PassStart => {
            let tx = begin_holder_transaction(holder, deadline, None).await?;
            let elapsed = started.elapsed();
            tx.rollback().await?;
            elapsed
        }
        Probe::CurrentSetting => {
            sqlx::query("SELECT current_setting('transaction_timeout')")
                .execute(&mut *holder)
                .await?;
            started.elapsed()
        }
        Probe::PgSettings => {
            sqlx::query(
                "SELECT setting FROM pg_catalog.pg_settings WHERE name = 'transaction_timeout'",
            )
            .execute(&mut *holder)
            .await?;
            started.elapsed()
        }
        Probe::CachedRead => {
            sqlx::query(READ).execute(&mut *holder).await?;
            started.elapsed()
        }
        Probe::UncachedRead => {
            sqlx::query(READ).persistent(false).execute(&mut *holder).await?;
            started.elapsed()
        }
        Probe::CommitAfterRowLock | Probe::CommitAfterRead => {
            let mut tx = holder.begin().await?;
            let read = if matches!(probe, Probe::CommitAfterRowLock) {
                "SELECT character_id FROM game_character_roots LIMIT 1 FOR SHARE"
            } else {
                "SELECT character_id FROM game_character_roots LIMIT 1"
            };
            let locked = sqlx::query(read).fetch_optional(&mut *tx).await?;
            if locked.is_none() {
                return Err(DurabilityError::InvalidStoredState);
            }
            started = Instant::now();
            tx.commit().await?;
            started.elapsed()
        }
    };
    Ok(elapsed)
}

/// The read right after it left the cache, the read after that, and the holder's prepared count.
async fn after_eviction(root: &DurabilityRoot) -> TestResult<(Duration, Duration, i64)> {
    let measured = crate::gameplay_transport::fixture_checkout(root.checkout_semantic_pass())?
        .run(|holder, _| {
            Box::pin(async move {
                sqlx::query(READ).execute(&mut **holder).await?;
                for index in 0..OTHER_STATEMENTS {
                    // Distinct texts on purpose; the only input is the loop counter.
                    let text = sqlx::AssertSqlSafe(format!("SELECT {index}::bigint"));
                    sqlx::query(text).execute(&mut **holder).await?;
                }
                let started = Instant::now();
                sqlx::query(READ).execute(&mut **holder).await?;
                let evicted = started.elapsed();
                let started = Instant::now();
                sqlx::query(READ).execute(&mut **holder).await?;
                let cached = started.elapsed();
                let prepared = sqlx::query_scalar("SELECT count(*) FROM pg_prepared_statements")
                    .fetch_one(&mut **holder)
                    .await?;
                Ok((evicted, cached, prepared))
            })
        })
        .await?;
    Ok(measured)
}
