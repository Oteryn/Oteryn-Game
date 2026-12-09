use super::{
    TestResult,
    e2e_mkt_rows::{PRICE, WARE, assert_return, seed_stock},
    fixture::{Harness, debug, id, registered_node, run},
    market_fixtures::snapshot,
    planned_world_reset_fixtures::reset_fixture,
    prepare_current_session,
};
use crate::{
    durability::{
        DurabilityError,
        fresh_admission::FreshAdmissionStore,
        market::{EndState, OfferState},
    },
    foundation::{ChannelId, CommandId, CommandRef, GameSessionId, WorldId},
    gameplay_transport::item_fence_of,
};
use oteryn_protocol_oteryn::market::MarketRequest;

// Crystal 201189f8 src/io/iomarket.cpp:174-253 returns residual escrow
// to the bank/Inbox. https://tibia.fandom.com/wiki/Market specifies 30 days.
const TERM_US: i64 = 30 * 24 * 60 * 60 * 1_000_000;
const HISTORY: MarketRequest = MarketRequest {
    action: 4,
    offer: [0; 16],
    definition: 0,
    amount: 0,
    price: 0,
    anonymous: false,
    page: 0,
};

fn pg_case(
    name: &'static str,
    body: impl AsyncFnOnce(String) -> TestResult + Send + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run(body).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "market expiry case panicked")??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn retained_offer(
    h: &Harness,
    offer: u8,
    side: i16,
    remaining: i32,
    created_at: i64,
) -> TestResult {
    sqlx::query(
        "INSERT INTO game_market_books VALUES(encode($1,'hex')::uuid,$2) ON CONFLICT DO NOTHING",
    )
    .bind(id(42).as_slice())
    .bind(WARE)
    .execute(&h.pool)
    .await?;
    // Model a retained offer after a fill. The original quantity was one higher.
    let reservation = if side == 2 { 1 } else { remaining };
    let escrow = if side == 1 {
        PRICE * i64::from(remaining)
    } else {
        0
    };
    sqlx::query(
        "INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,
            side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,
            state,escrow_gold,held_credit_gold,inbox_reservation)
         SELECT encode($1,'hex')::uuid,world_id,$2,'definition-r1',$3,account_id,character_id,
           $4,$5+1,$5,$6,$6+$7,1,$8,0,$9 FROM game_character_roots
         WHERE character_id=encode($10,'hex')::uuid",
    )
    .bind(id(offer).as_slice())
    .bind(WARE)
    .bind(side)
    .bind(PRICE)
    .bind(remaining)
    .bind(created_at)
    .bind(TERM_US)
    .bind(escrow)
    .bind(reservation)
    .bind(id(41).as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_inbox_counters(character_id,market_reserved)
         VALUES(encode($1,'hex')::uuid,$2)
         ON CONFLICT(character_id) DO UPDATE
         SET market_reserved=game_character_inbox_counters.market_reserved+EXCLUDED.market_reserved",
    )
    .bind(id(41).as_slice()).bind(reservation).execute(&h.pool).await?;
    Ok(())
}

async fn bank(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(balance),0)::bigint FROM game_account_bank_balances
         WHERE account_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(id(40).as_slice())
    .bind(id(42).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

#[test]
fn f_e06_previous_world_owner_cannot_continue_expiring_after_handoff() -> TestResult {
    pg_case(
        "f_e06_previous_world_owner_cannot_continue_expiring_after_handoff",
        async |admin| {
            let h = Harness::create_with_admission_seed(admin, "e06_handoff", true, false).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let channel = ChannelId::decode(&id(43)).map_err(debug)?;
            retained_offer(&h, 190, 1, 1, 1).await?;
            retained_offer(&h, 191, 1, 2, 2).await?;
            let initial = bank(&h).await?;

            // The first step of a multi-offer pass commits before the assignment changes.
            assert!(h.root.advance_market(&authority, &h.node, world).await?);
            assert_eq!(bank(&h).await?, initial + PRICE);
            let successor = registered_node(&h.root, 2).await?;
            reset_fixture::replace(&h, world, channel, &successor).await?;
            let before_refusal = snapshot(&h).await?;
            assert!(matches!(
                h.root.advance_market(&authority, &h.node, world).await,
                Err(DurabilityError::Unavailable)
            ));
            assert_eq!(snapshot(&h).await?, before_refusal);

            assert!(h.root.advance_market(&authority, &successor, world).await?);
            assert_eq!(bank(&h).await?, initial + 3 * PRICE);
            assert!(!h.root.advance_market(&authority, &successor, world).await?);
            assert_eq!(bank(&h).await?, initial + 3 * PRICE);
            drop(authority);
            drop(seal);
            h.cleanup().await
        },
    )
}

#[test]
fn f_e06_world_pass_returns_residual_escrow_at_the_thirty_day_boundary() -> TestResult {
    pg_case(
        "f_e06_world_pass_returns_residual_escrow_at_the_thirty_day_boundary",
        async |admin| {
            let h = Harness::create_with_admission_seed(admin, "e06_residual", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            // Override the scheduler's unqualified SQL clock on new connections in
            // this disposable database. The secured settlement writer keeps its
            // own clock, which is ahead of the fixture's virtual deadline.
            sqlx::raw_sql(
                "CREATE SCHEMA e06_clock;
             CREATE TABLE e06_clock.time AS
               SELECT pg_catalog.clock_timestamp() - interval '10 seconds' AS value;
             CREATE FUNCTION e06_clock.clock_timestamp() RETURNS timestamptz
               LANGUAGE sql STABLE RETURN (SELECT value FROM e06_clock.time);
             DO $clock$ BEGIN
               EXECUTE format('ALTER DATABASE %I SET search_path TO e06_clock, pg_catalog, public',
                              current_database());
             END $clock$;",
            )
            .execute(&h.pool)
            .await?;
            let before_deadline: i64 = sqlx::query_scalar(
                "SELECT (extract(epoch FROM value)*1000000)::bigint FROM e06_clock.time",
            )
            .fetch_one(&h.pool)
            .await?;
            let deadline = before_deadline + 1;
            retained_offer(&h, 190, 1, 2, deadline - TERM_US).await?;
            retained_offer(&h, 191, 2, 1, deadline - TERM_US).await?;
            seed_stock(&h, 1).await?;
            let mut seed = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *seed)
                .await?;
            sqlx::query("WITH stock AS (
            DELETE FROM game_item_character_depot_locations WHERE item_instance_id=encode($1,'hex')::uuid
            RETURNING item_instance_id,world_id)
            INSERT INTO game_item_market_escrow_locations
            SELECT item_instance_id,world_id,encode($2,'hex')::uuid,1 FROM stock")
            .bind(id(200).as_slice()).bind(id(191).as_slice()).execute(&mut *seed).await?;
            sqlx::query("DELETE FROM game_character_depot_box_counters WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).execute(&mut *seed).await?;
            seed.commit().await?;
            let initial = bank(&h).await?;

            let scheduler = h.independent_root()?;
            assert!(scheduler.maintain_ready_once().await?);
            let scheduler_authority = scheduler
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let advance = || scheduler.advance_market(&scheduler_authority, &h.node, world);
            let open = snapshot(&h).await?;
            assert!(!advance().await?, "one microsecond before expiry");
            assert_eq!(snapshot(&h).await?, open);
            let tick = || {
                sqlx::query("UPDATE e06_clock.time SET value=value+interval '1 microsecond'")
                    .execute(&h.pool)
            };
            tick().await?;
            assert!(advance().await?, "buy expiry exactly at the deadline");
            assert_eq!(bank(&h).await?, initial + 2 * PRICE);
            tick().await?;
            assert!(
                advance().await?,
                "sell expiry one microsecond after the deadline"
            );
            assert!(!advance().await?, "no outstanding escrow");
            drop(scheduler_authority);
            assert_eq!(bank(&h).await?, initial + 2 * PRICE);
            assert_return(&h, id(191), 200, 4).await?;
            let persisted: Vec<(i16, i64, i16, String, i32)> = sqlx::query_as(
                "SELECT side,expires_at_us-created_at_us,state,escrow_gold::text,inbox_reservation
             FROM game_market_offers ORDER BY side",
            )
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(
                persisted,
                [
                    (1, TERM_US, 4, "0".into(), 0),
                    (2, TERM_US, 4, "0".into(), 0)
                ]
            );

            let current = FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(GameSessionId::decode(&id(50)).map_err(debug)?)
                .await?
                .0;
            let fence = item_fence_of(current).ok_or("current item fence")?;
            let before = snapshot(&h).await?;
            let history = h
                .root
                .query_market(&authority, &h.node, fence, HISTORY, String::new())
                .await?;
            let mut entries: Vec<_> = history
                .iter()
                .map(|(offer, amount)| {
                    assert_eq!(offer.state, OfferState::Ended(EndState::Expired));
                    (*offer.id.as_bytes(), *amount)
                })
                .collect();
            entries.sort_unstable();
            assert_eq!(entries, [(id(190), Some(2)), (id(191), Some(1))]);
            assert_eq!(snapshot(&h).await?, before);
            drop(authority);
            drop(seal);
            h.cleanup().await
        },
    )
}

#[test]
fn f_e06_lost_expiry_ack_and_competing_cancel_refund_once() -> TestResult {
    pg_case(
        "f_e06_lost_expiry_ack_and_competing_cancel_refund_once",
        async |admin| {
            use super::full_world_support::relogin_from;
            use crate::durability::{
                fresh_admission::ExpiredLossReleaseV1, with_stalled_commit_response,
            };
            use crate::gameplay_transport::canonical_uuid;
            use std::time::Duration;
            use tokio::time::{Instant, timeout};

            let h = Harness::create_with_admission_seed(admin, "e06_ack", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let competing = h.independent_root()?;
            assert!(competing.maintain_ready_once().await?);
            let competing_authority = competing
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            retained_offer(&h, 190, 1, 2, 1).await?;
            let initial = bank(&h).await?;
            let store = FreshAdmissionStore::from_root(competing.clone());
            let session = GameSessionId::decode(&id(50)).map_err(debug)?;
            let current = store.current_session(session).await?;
            let transport = current.current_transport().ok_or("original transport")?;
            let fence = item_fence_of(current).ok_or("current item fence")?;
            let command = CommandRef::new(fence.game_session_id, CommandId::new(1).map_err(debug)?);
            let cancel = MarketRequest {
                action: 7,
                offer: id(190),
                ..HISTORY
            };

            let expire = with_stalled_commit_response(h.root.advance_market_by(
                &authority,
                &h.node,
                world,
                Instant::now() + Duration::from_secs(4),
            ));
            let compete = async {
                // Independent reads see COMMIT while the scheduler still awaits its reply.
                timeout(Duration::from_secs(3), async {
                    while bank(&h).await? == initial {
                        tokio::task::yield_now().await;
                    }
                    Ok::<_, Box<dyn std::error::Error>>(())
                })
                .await??;
                let cancel = || {
                    competing.commit_market(
                        &competing_authority,
                        &h.node,
                        fence,
                        command,
                        cancel,
                        None,
                        0,
                    )
                };
                let history = || {
                    competing.query_market(
                        &competing_authority,
                        &h.node,
                        fence,
                        HISTORY,
                        String::new(),
                    )
                };
                let (reply, rows) = tokio::join!(cancel(), history());
                let reply = reply?;
                assert_eq!(reply.code, 6);
                let rows = rows?;
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].0.state, OfferState::Ended(EndState::Expired));
                assert_eq!(rows[0].1, Some(2));
                assert_eq!(cancel().await?, reply);
                assert_eq!(history().await?, rows);

                let released = store
                    .release_logout_session(session, &canonical_uuid(&id(40)), transport)
                    .await?;
                assert!(matches!(released, ExpiredLossReleaseV1::Released { .. }));
                let (successor, _) =
                    relogin_from(&h.pool, &competing, id(41), id(40), id(110), None).await?;
                let successor_fence = item_fence_of(store.current_session(successor).await?)
                    .ok_or("successor item fence")?;
                assert!(
                    successor_fence.character_lease_generation > fence.character_lease_generation
                );
                assert!(matches!(
                    cancel().await,
                    Err(DurabilityError::InvalidStoredState)
                ));
                assert!(matches!(
                    history().await,
                    Err(DurabilityError::InvalidStoredState)
                ));
                assert_eq!(
                    competing
                        .query_market(
                            &competing_authority,
                            &h.node,
                            successor_fence,
                            HISTORY,
                            String::new(),
                        )
                        .await?,
                    rows
                );
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let ((result, withheld), competing_result) = tokio::join!(expire, compete);
            assert!(withheld, "expiry must reach the post-COMMIT fault");
            assert!(
                matches!(result, Err(DurabilityError::CommitOutcomeUnknown)),
                "{result:?}"
            );
            competing_result?;
            assert!(
                !competing
                    .advance_market(&competing_authority, &h.node, world)
                    .await?
            );
            assert_eq!(bank(&h).await?, initial + 2 * PRICE);
            let terminal: (i16, String, i64, i64) = sqlx::query_as(
                "SELECT state,escrow_gold::text,
              (SELECT count(*) FROM game_market_settlements WHERE kind IN (3,4)),
              (SELECT count(*) FROM game_market_history)
             FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid",
            )
            .bind(id(190).as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(terminal, (4, "0".into(), 1, 1));
            drop(competing_authority);
            drop(authority);
            drop(seal);
            h.cleanup().await
        },
    )
}
