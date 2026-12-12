use super::coin_platform_fixtures as platform;
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::worker_liveness::{self, Disposition, Item, Observation, Violations};
use super::{TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{GameSessionId, WorldId};
use crate::gameplay_transport::{
    canonical_uuid, coin_market::reconcile_coin_market, item_fence_of,
};
use crate::native_admission_source::coins::{CoinClient, Error, Transport};
use oteryn_protocol_oteryn::coin_market::Request;
use std::future::Future;
use std::pin::Pin;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

struct ObservedPlatform {
    peer: platform::Peer,
    poison: String,
    attempts: Arc<AtomicU64>,
}

impl Transport for ObservedPlatform {
    fn exchange<'a>(
        &'a mut self,
        method: &'a str,
        path: &'a str,
        body: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(u16, Vec<u8>), Error>> + Send + 'a>> {
        if method == "POST" && body.contains(&self.poison) {
            self.attempts.fetch_add(1, Ordering::Relaxed);
            return Box::pin(async { Ok((409, br#"{"result":"idempotency_conflict"}"#.to_vec())) });
        }
        self.peer.exchange(method, path, body)
    }
}

#[test]
fn coin_market_worker_liveness_parks_bad_operation_and_finishes_successor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }

    scenario_thread::run_async(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "coin_liveness", true, false).await?;
        scenario_thread::with_fixture(harness, async |harness| {
            worker_liveness::assert_allowlisted(
                "trade-01",
                exercise(harness).await?,
                Violations::POISON_PENDING,
            );
            Ok(())
        })
        .await
    })
}

async fn exercise(harness: &Harness) -> TestResult<Violations> {
    prepare_current_session(harness).await?;
    super::item_forge_fusion_fixtures::fixture::seed_bank(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = super::Dependencies::new()?;
    let session: GameSessionId = deps.admitted.game_session_id;
    let world: WorldId = deps.admitted.world_id;
    super::maintain_ready(&harness.root).await?;
    let current = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?
        .0;
    let fence = item_fence_of(current).ok_or("current coin-market item fence")?;
    let player = harness
        .root
        .coin_owner(&authority, &harness.node, world, Some(fence))?;
    let worker = harness
        .root
        .coin_owner(&authority, &harness.node, world, None)?;
    let peer = platform::Shared::default();
    peer.lock()
        .map_err(|_| "coin Platform fixture")?
        .wallets
        .insert(
            canonical_uuid(&id(40)),
            platform::Wallet {
                transferable: 100,
                ..Default::default()
            },
        );
    let poison = id(101);
    let valid = id(102);
    let attempts = Arc::new(AtomicU64::new(0));
    let mut client = CoinClient::new(Box::new(ObservedPlatform {
        peer: platform::Peer(peer),
        poison: canonical_uuid(&poison),
        attempts: Arc::clone(&attempts),
    }))
    .with_market_enabled(true);
    let result = worker_liveness::exercise(
        6,
        async |item| {
            let operation = match item {
                Item::Poison => poison,
                Item::Valid => valid,
            };
            super::maintain_ready(&harness.root).await?;
            let prepared = player
                .prepare(Request {
                    action: 3,
                    amount: 10,
                    price: 100,
                    operation,
                    ..Default::default()
                })
                .await?;
            assert_eq!(prepared["pending"], true);
            Ok(())
        },
        async || {
            super::maintain_ready(&harness.root).await?;
            let _ = reconcile_coin_market(&worker, &mut client).await;
            Ok(())
        },
        async || {
            let poison_phase: i16 =
                sqlx::query_scalar("SELECT phase FROM game_coin_operations WHERE operation_id=$1")
                    .bind(sqlx::types::Uuid::from_bytes(poison))
                    .fetch_one(&harness.pool)
                    .await?;
            let (valid_phase, has_receipt): (i16, bool) = sqlx::query_as(
                "SELECT phase, EXISTS(SELECT 1 FROM game_coin_receipts r
                     WHERE r.operation_id=o.operation_id)
                 FROM game_coin_operations o WHERE operation_id=$1",
            )
            .bind(sqlx::types::Uuid::from_bytes(valid))
            .fetch_one(&harness.pool)
            .await?;
            Ok(Observation {
                poison: match poison_phase {
                    2 => Disposition::Parked,
                    1 => Disposition::Completed,
                    _ => Disposition::Pending,
                },
                valid: match (valid_phase, has_receipt) {
                    (1, true) => Disposition::Completed,
                    (2, _) => Disposition::Parked,
                    _ => Disposition::Pending,
                },
                poison_attempts: attempts.load(Ordering::Relaxed),
            })
        },
    )
    .await?;
    assert!(
        attempts.load(Ordering::Relaxed) > 0,
        "the worker must encounter the refusal"
    );
    Ok(result)
}
