//! Store services without a buyer session: the worker decides listed services,
//! settles refunds, closes refunded purchases and repeats a lost purchase, and the
//! restore tool settles what Platform reopened.
#![allow(clippy::expect_used)]

use super::TestResult;
use super::fixture::{Harness, debug, id};
use super::store_service_fixtures::{
    OFFER, PRICE, Platform, Unit, buyer, case, revision, wildcards,
};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::gameplay_transport::store::service_worker::{Worker, forget_conflict};
use crate::gameplay_transport::{
    StoreServiceRestoreError, reopened_store_services, restore_store_services,
    run_store_receipt_outbox,
};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// Run the production worker until Platform holds this many receipts and every one is
/// acknowledged. A worker stopped between the two legally sends the receipt again.
async fn outbox(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    platform: &Platform,
    receipts: usize,
) -> TestResult {
    let published = async {
        while platform.receipts().len() < receipts {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        while sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM game_store_service_receipts
             WHERE acknowledged_at IS NULL)",
        )
        .fetch_one(&h.pool)
        .await?
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        TestResult::Ok(())
    };
    tokio::select! {
        () = run_store_receipt_outbox(&h.root, authority, platform.client()) => {
            Err("Store worker exited".into())
        }
        result = tokio::time::timeout(Duration::from_secs(20), published) => {
            result.map_err(|_| format!("Store worker: {:?}", platform.receipts()))?
        }
    }
}

async fn settle(h: &Harness) -> TestResult {
    let (account, world) = buyer(h).await?;
    let unit = |seed| Unit {
        h,
        account,
        world,
        seed,
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let platform = Platform::default();

    // A service of an unknown catalogue stays pending behind an alarm and does not
    // hold up the next one.
    let (unknown, known) = (unit(60), unit(65));
    known.reserve(true).await?;
    platform.0.lock().expect("script").listed =
        vec![unknown.intent(&"1".repeat(64)), known.intent(revision())];
    outbox(h, &authority, &platform, 1).await?;
    assert_eq!(
        platform.receipts(),
        [(known.operation().into(), "STORE_OK".into())]
    );
    assert_eq!(wildcards(h).await?, 5);
    assert!(!unknown.decided().await?);
    platform.0.lock().expect("script").listed.clear();

    // Platform refunded an undelivered unit: only the reservation goes away.
    let refunded = unit(70);
    refunded.reserve(true).await?;
    platform
        .0
        .lock()
        .expect("script")
        .refunded
        .insert(refunded.operation());
    let mut client = platform.client();
    Worker::default()
        .settle_purchases(&h.root, &authority, &mut client)
        .await;
    assert!(!refunded.reserved().await?);
    assert_eq!(platform.receipts().len(), 1);

    // Platform takes a unit back. One that was not delivered never will be, and one
    // that was delivered stays with its buyer.
    let returned = unit(80);
    returned.reserve(true).await?;
    {
        let mut script = platform.0.lock().expect("script");
        script.unlisted = vec![known.intent(revision()), returned.intent(revision())];
        script.listed = vec![known.refund_intent(), returned.refund_intent()];
    }
    outbox(h, &authority, &platform, 4).await?;
    assert_eq!(
        platform.receipts()[1..],
        [
            (known.refund().into(), "STORE_LINE_ALREADY_CLAIMED".into()),
            (returned.refund().into(), "STORE_OK".into()),
            (returned.operation().into(), "STORE_LINE_REVOKED".into()),
        ]
    );
    assert!(!returned.reserved().await?);
    assert_eq!(wildcards(h).await?, 5);

    // This reservation stays pending, so it comes last: an account holds one
    // pending Prey wildcard purchase per world (4227).
    // A conflict may hide an accepted purchase, so the reservation stays and the
    // same worker does not ask again.
    let lost = unit(75);
    lost.reserve(false).await?;
    let mut worker = Worker::default();
    for _ in 0..3 {
        worker
            .settle_purchases(&h.root, &authority, &mut client)
            .await;
    }
    assert_eq!(platform.0.lock().expect("script").purchases.len(), 1);
    assert!(lost.reserved().await?);

    // After a restart the request is repeated and its answer kept with its history.
    forget_conflict(&id(75));
    platform.0.lock().expect("script").accept = Some((lost.order(), lost.operation()));
    Worker::default()
        .settle_purchases(&h.root, &authority, &mut client)
        .await;
    {
        let script = platform.0.lock().expect("script");
        assert_eq!(script.purchases.len(), 2);
        assert_eq!(script.purchases[0], script.purchases[1]);
        assert_eq!(script.purchases[1]["offer_key"], OFFER);
        assert_eq!(script.purchases[1]["unit_price"], PRICE.to_string());
    }
    assert!(
        lost.check(
            "SELECT EXISTS (SELECT 1 FROM store_purchase_requests p
                 JOIN game_store_purchase_history h USING (purchase_request_id)
                 WHERE p.purchase_request_id='{p}' AND p.state=2)"
        )
        .await?
    );
    assert!(lost.reserved().await?);
    assert_eq!(wildcards(h).await?, 5);
    eprintln!("STORE_SERVICE_WORKER_CASE_COMPLETED");
    Ok(())
}

/// A row that nothing can settle stays, and the row after it is settled in the same
/// turn: once in the reservations and once in the outbox.
async fn successors(h: &Harness) -> TestResult {
    let (account, world) = buyer(h).await?;
    let unit = |seed| Unit {
        h,
        account,
        world,
        seed,
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let platform = Platform::default();
    let mut client = platform.client();

    // An account holds one pending Prey wildcard purchase per world (4227).
    let elsewhere = Unit {
        world: id(61),
        ..unit(60)
    };
    let (unknown, refunded) = (elsewhere, unit(65));
    unknown.reserve(true).await?;
    refunded.reserve(true).await?;
    unknown
        .force(
            "UPDATE game_store_purchase_history SET catalog_revision=repeat('1',64)
             WHERE purchase_request_id='{p}'",
        )
        .await?;
    platform.0.lock().expect("script").refunded = BTreeSet::from([refunded.operation()]);
    Worker::default()
        .settle_purchases(&h.root, &authority, &mut client)
        .await;
    assert!(unknown.reserved().await?);
    assert!(!refunded.reserved().await?);

    let (unreadable, owed) = (unit(70), unit(75));
    platform.0.lock().expect("script").lose_receipts = true;
    for refusal in [&unreadable, &owed] {
        platform.0.lock().expect("script").listed = vec![refusal.intent(revision())];
        let unanswered = restore_store_services(&h.root, &authority, &mut client).await;
        assert!(unanswered.is_err(), "{unanswered:?}");
        assert!(refusal.decided().await?);
    }
    {
        let mut script = platform.0.lock().expect("script");
        script.listed.clear();
        script.lose_receipts = false;
    }
    unreadable
        .force(
            "UPDATE game_store_service_decisions SET intent='\\x00'::bytea || intent
             WHERE operation_id='{o}'",
        )
        .await?;
    Worker::default()
        .publish_pending(&h.root, &authority, &mut client)
        .await;
    assert_eq!(
        platform.receipts(),
        [(
            owed.operation().into(),
            "STORE_SERVICE_TARGET_INELIGIBLE".into()
        )]
    );
    eprintln!("STORE_SERVICE_SUCCESSORS_CASE_COMPLETED");
    Ok(())
}

async fn next_generation(h: &Harness, request: u8) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let previous = seal.record().recovery_generation;
    let issued_at = seal.record().issued_at + 1;
    drop(seal);
    let transition = h
        .recovery
        .begin_recovery(previous, id(request), issued_at)
        .map_err(debug)?;
    h.root
        .reconcile_character_recovery(&transition)
        .await
        .map_err(debug)?;
    Ok(())
}

async fn restore(h: &Harness) -> TestResult {
    let (account, world) = buyer(h).await?;
    let unit = |seed| Unit {
        h,
        account,
        world,
        seed,
    };
    let platform = Platform::default();
    let mut client = platform.client();
    let seal = h.recovery.seal_current().map_err(debug)?;
    // Two refusals were decided before the restores, and no receipt got an answer.
    let (declined, conflicting) = (unit(75), unit(80));
    platform.0.lock().expect("script").lose_receipts = true;
    {
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        for refusal in [&declined, &conflicting] {
            platform.0.lock().expect("script").listed = vec![refusal.intent(revision())];
            let unanswered = restore_store_services(&h.root, &authority, &mut client).await;
            assert!(unanswered.is_err(), "{unanswered:?}");
            assert!(refusal.decided().await?);
        }
    }
    let first = {
        // Platform refunded both units. It took the first receipt of one of them.
        let mut script = platform.0.lock().expect("script");
        script.listed.clear();
        let first = script.lost[0].clone();
        assert_eq!(first["operation_id"], declined.operation());
        script.held = BTreeMap::from([
            (declined.operation(), Some(first.clone())),
            (conflicting.operation(), None),
        ]);
        script.refunded = BTreeSet::from([declined.operation(), conflicting.operation()]);
        first
    };
    drop(seal);
    next_generation(h, 181).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    {
        // The first restore writes a receipt of its generation for each of them.
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let unanswered = restore_store_services(&h.root, &authority, &mut client).await;
        assert!(unanswered.is_err(), "{unanswered:?}");
    }
    platform.0.lock().expect("script").lose_receipts = false;
    drop(seal);
    next_generation(h, 182).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let generation = seal.record().recovery_generation.to_string();
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;

    // One unknown catalogue stops the tool before its first decision.
    let (kept, forgotten, unknown) = (unit(60), unit(65), unit(70));
    kept.reserve(true).await?;
    platform.0.lock().expect("script").listed = vec![
        kept.intent(revision()),
        forgotten.intent(revision()),
        unknown.intent(&"1".repeat(64)),
    ];
    let refused = restore_store_services(&h.root, &authority, &mut client).await;
    assert!(
        matches!(&refused, Err(StoreServiceRestoreError::Unsettled { operation_id, .. })
            if *operation_id == unknown.operation()),
        "{refused:?}"
    );
    assert!(!kept.decided().await?);
    assert!(platform.receipts().is_empty());

    // The restored state still holds one purchase. It lost the other.
    platform.0.lock().expect("script").listed.pop();
    let settled = restore_store_services(&h.root, &authority, &mut client)
        .await
        .map_err(debug)?;
    assert_eq!(settled, 2);
    {
        let script = platform.0.lock().expect("script");
        let [kept_receipt, forgotten_receipt, old_receipt] = &script.receipts[..] else {
            return Err(format!("{:?}", script.receipts).into());
        };
        for (receipt, unit, code) in [
            (kept_receipt, &kept, "STORE_OK"),
            (
                forgotten_receipt,
                &forgotten,
                "STORE_SERVICE_TARGET_INELIGIBLE",
            ),
        ] {
            assert_eq!(receipt["operation_id"], unit.operation());
            assert_eq!(receipt["result_code"], code);
            assert_eq!(receipt["recovery_generation"], generation.as_str());
        }
        // Platform takes only the receipt from before both restores.
        assert_eq!(*old_receipt, first);
    }
    assert_eq!(wildcards(h).await?, 5);
    // Every receipt of the other refusal conflicts, and Platform says why.
    for refusal in [&declined, &conflicting] {
        assert!(
            refusal
                .check(
                    "SELECT count(*)=3 AND bool_and(acknowledged_at IS NOT NULL)
                     FROM game_store_service_receipts WHERE operation_id='{o}'"
                )
                .await?
        );
    }
    // Nothing is left for a second run.
    let again = restore_store_services(&h.root, &authority, &mut client)
        .await
        .map_err(debug)?;
    assert_eq!(again, 0);
    assert_eq!(platform.receipts().len(), 3);

    // Platform refunded a reopened unit. It is closed here without a receipt, and the
    // next one is still settled.
    // Both are pending at once: an account holds one Prey wildcard purchase per world.
    let elsewhere = Unit {
        world: id(86),
        ..unit(85)
    };
    let (gone, live) = (elsewhere, unit(90));
    gone.reserve(true).await?;
    live.reserve(true).await?;
    {
        let mut script = platform.0.lock().expect("script");
        script.listed = vec![gone.intent(revision()), live.intent(revision())];
        script.refunded.insert(gone.operation());
    }
    let reopened = reopened_store_services(&mut client).await.map_err(debug)?;
    assert_eq!((reopened.open.len(), reopened.refunded.len()), (1, 1));
    let settled = restore_store_services(&h.root, &authority, &mut client)
        .await
        .map_err(debug)?;
    assert_eq!(settled, 2);
    assert!(!gone.reserved().await?);
    assert_eq!(platform.receipts().len(), 4);
    assert_eq!(
        platform.receipts().last(),
        Some(&(live.operation().into(), "STORE_OK".into()))
    );
    assert_eq!(wildcards(h).await?, 10);

    // A refunded unit that this store has applied needs an operator, and the operation
    // of another Store profile is not a service. Neither holds up the unit after them.
    let (foreign, last) = (unit(95), unit(100));
    foreign
        .force("INSERT INTO game_store_restore_conflicts (operation_id) VALUES ('{o}')")
        .await?;
    last.reserve(true).await?;
    {
        let mut script = platform.0.lock().expect("script");
        script.listed = vec![
            live.intent(revision()),
            foreign.intent(revision()),
            last.intent(revision()),
        ];
        script
            .refunded
            .extend([foreign.operation(), live.operation(), last.operation()]);
    }
    let stuck = restore_store_services(&h.root, &authority, &mut client).await;
    assert!(
        matches!(&stuck, Err(StoreServiceRestoreError::Unsettled { operation_id, .. })
            if *operation_id == live.operation()),
        "{stuck:?}"
    );
    assert!(last.decided().await?);
    assert!(!last.reserved().await?);
    assert!(!foreign.decided().await?);
    platform
        .0
        .lock()
        .expect("script")
        .listed
        .retain(|intent| intent["operation_id"] != live.operation());
    let settled = restore_store_services(&h.root, &authority, &mut client)
        .await
        .map_err(debug)?;
    assert_eq!(settled, 1);
    assert_eq!(platform.receipts().len(), 4);
    eprintln!("STORE_SERVICE_RESTORE_CASE_COMPLETED");
    Ok(())
}

#[test]
fn store_service_worker_settles_services_without_a_session() -> TestResult {
    case("store_service_worker", settle)
}

#[test]
fn store_service_worker_liveness_keeps_unsettled_rows_and_settles_successors() -> TestResult {
    case("store_service_successors", successors)
}

#[test]
fn store_service_restore_gives_every_reopened_service_a_receipt() -> TestResult {
    case("store_service_restore", restore)
}
