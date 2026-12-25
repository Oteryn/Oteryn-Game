use super::fixture::{Harness, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::worker_liveness::{self, Disposition, Item, Observation, Violations};
use super::{TestResult, maintain_ready};
use crate::durability::DurabilityError;
use crate::durability::platform_streams::{
    PageOutcome, PlatformStream, SecurityRevocation, StreamPage,
};
use sqlx::types::Uuid;
use std::cell::{Cell, RefCell};

#[test]
fn security_revocation_worker_liveness_parks_refused_generation_and_advances_cursor() -> TestResult
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "revocation_liveness", true, false).await?;
        scenario_thread::with_fixture(h, exercise).await
    })
}

async fn exercise(h: &Harness) -> TestResult {
    let account = id(40);
    let poison = id(91);
    let valid = id(92);
    sqlx::query("INSERT INTO game_security_revocation_floors(account_id,native_security_generation) VALUES ($1,2)")
        .bind(Uuid::from_bytes(account)).execute(&h.pool).await?;
    let items = RefCell::new(Vec::new());
    let attempts = Cell::new(0);
    let stream = PlatformStream::SecurityRevocations;
    let result = worker_liveness::exercise(
        4,
        async |item| {
            let (revocation_id, native_security_generation) = match item {
                Item::Poison => (poison, 1),
                Item::Valid => (valid, 3),
            };
            items.borrow_mut().push(SecurityRevocation {
                revocation_id,
                account_id: account,
                native_security_generation,
                cause: 1,
                effective_at_ms: 1_700_000_000_000,
            });
            Ok(())
        },
        async || {
            maintain_ready(&h.root).await?;
            let after = h.root.platform_stream_cursor(stream).await?;
            let (batch, next) = if after.as_deref() == Some("v1:2") {
                (Vec::new(), None)
            } else {
                let batch = items.borrow().clone();
                let next = (!batch.is_empty()).then(|| format!("v1:{}", batch.len()));
                (batch, next)
            };
            maintain_ready(&h.root).await?;
            match h
                .root
                .apply_platform_stream_page(after, StreamPage::SecurityRevocations(batch), next)
                .await
            {
                Ok(PageOutcome::SecurityRevocationsCommitted(_)) => Ok(()),
                Err(DurabilityError::InvalidStoredState) => {
                    attempts.set(attempts.get() + 1);
                    Ok(())
                }
                Err(error) => Err(error.into()),
                Ok(_) => Err("unexpected revocation page disposition".into()),
            }
        },
        async || {
            maintain_ready(&h.root).await?;
            let advanced = h.root.platform_stream_cursor(stream).await?.as_deref() == Some("v1:2");
            let (poison_applied, valid_applied): (bool, bool) = sqlx::query_as(
                "SELECT EXISTS(SELECT 1 FROM game_security_revocations WHERE revocation_id=$1),
                        EXISTS(SELECT 1 FROM game_security_revocations WHERE revocation_id=$2)",
            )
            .bind(Uuid::from_bytes(poison))
            .bind(Uuid::from_bytes(valid))
            .fetch_one(&h.pool)
            .await?;
            Ok(Observation {
                poison: if poison_applied {
                    Disposition::Completed
                } else if advanced {
                    Disposition::Parked
                } else {
                    Disposition::Pending
                },
                valid: if advanced && valid_applied {
                    Disposition::Completed
                } else {
                    Disposition::Pending
                },
                poison_attempts: attempts.get(),
            })
        },
    )
    .await?;
    assert!(attempts.get() > 0 || !result.poison_not_parked);
    worker_liveness::assert_allowlisted("security-revocation-page", result, Violations::BLOCKED);
    Ok(())
}
