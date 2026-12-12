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
use crate::native_admission_source::coins::{
    CoinClient, Error, Request as PlatformRequest, Transport,
};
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
fn coin_market_worker_liveness_settles_refused_operation_and_finishes_successor() -> TestResult {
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
                Violations::NONE,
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
    let shared = Arc::clone(&peer);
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
            let (poison_phase, poison_error): (i16, String) = sqlx::query_as(
                "SELECT phase, last_error FROM game_coin_operations WHERE operation_id=$1",
            )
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
                // A final refusal settles the operation with its code; a retried one
                // stays in phase 0 and counts as pending.
                poison: match (poison_phase, poison_error.as_str()) {
                    (1, "idempotency_conflict") => Disposition::Parked,
                    (1, _) => Disposition::Completed,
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
    let operation = canonical_uuid(&poison);
    // The client sees the final refusal, not a confirmation.
    let replay = player
        .prepare(Request {
            action: 3,
            amount: 10,
            price: 100,
            operation: poison,
            ..Default::default()
        })
        .await?;
    assert_eq!(
        (replay["result"].as_str(), replay["pending"].as_bool()),
        (Some("idempotency_conflict"), Some(false))
    );
    let detail = player.detail(operation.clone()).await?;
    assert_eq!(
        (detail["result"].as_str(), detail["pending"].as_bool()),
        (Some("idempotency_conflict"), Some(false))
    );
    let gold = async || -> TestResult<(i64, i64)> {
        Ok(sqlx::query_as(
            "SELECT COALESCE(SUM(escrow_delta),0)::bigint, count(*)
               FROM game_coin_gold_events WHERE operation_id=$1",
        )
        .bind(sqlx::types::Uuid::from_bytes(poison))
        .fetch_one(&harness.pool)
        .await?)
    };
    let (escrow, events) = gold().await?;
    assert_eq!(escrow, 0, "the refused sell releases its held fee");
    // A slower reconciler can still bring the Platform's reservation for the refused sell.
    // It is released on the Platform; the fee is not released a second time.
    let mut honest =
        CoinClient::new(Box::new(platform::Peer(Arc::clone(&shared)))).with_market_enabled(true);
    let reserve = PlatformRequest::Reserve {
        operation: operation.clone(),
        account: canonical_uuid(&id(40)),
        amount: 10,
        price: 100,
    };
    let Ok(proof) = honest.receipt(&reserve).await? else {
        return Err("the Platform must accept the late reservation".into());
    };
    let reserved = |shared: &platform::Shared| -> TestResult<i64> {
        Ok(shared
            .lock()
            .map_err(|_| "coin Platform fixture")?
            .reservations
            .get(&operation)
            .map_or(0, |(_, left)| *left))
    };
    assert_eq!(reserved(&shared)?, 10);
    worker.finish(operation.clone(), proof).await?;
    // A replayed reply queues no second release.
    let Ok(replayed) = honest.receipt(&reserve).await? else {
        return Err("the Platform must replay the late reservation".into());
    };
    worker.finish(operation.clone(), replayed).await?;
    let releases = async || -> TestResult<Vec<i16>> {
        Ok(sqlx::query_scalar(
            "SELECT phase FROM game_coin_operations WHERE parent=$1 AND kind='release'",
        )
        .bind(sqlx::types::Uuid::from_bytes(poison))
        .fetch_all(&harness.pool)
        .await?)
    };
    assert_eq!(releases().await?, [0]);
    for _ in 0..3 {
        if releases().await? == [1] {
            break;
        }
        super::maintain_ready(&harness.root).await?;
        assert!(reconcile_coin_market(&worker, &mut honest).await);
    }
    assert_eq!(releases().await?, [1]);
    assert_eq!(reserved(&shared)?, 0, "the late reservation is released");
    assert_eq!(
        gold().await?,
        (0, events),
        "no gold moves for the late reservation"
    );
    let detail = player.detail(operation).await?;
    assert_eq!(detail["result"].as_str(), Some("idempotency_conflict"));
    Ok(result)
}
