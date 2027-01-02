//! My History states each settlement of the asking Character, not the later state of its offer.
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{TestResult, prepare_current_session};
use crate::durability::market::{EndState, LIFETIME_US, OfferState, Side};
use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::market::MarketRequest;
use sqlx::types::Uuid;

#[test]
fn history_shows_the_execution_price_side_and_end_of_each_settlement() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "market_history_settle", true, false)
            .await?;
        scenario_thread::with_fixture(h, exercise).await
    })
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(GameSessionId::decode(&id(50)).map_err(debug)?)
            .await?
            .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("current item fence")?;
    let uuid = |tail| Uuid::from_bytes(id(tail));

    // Settled rows only: the player's 150-gold buy took an older 100-gold sell, then the player
    // took one unit of a sell offer of a peer that stays open.
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query("INSERT INTO game_market_books VALUES ($1,'oteryn:item.tibia.i3031')")
        .bind(uuid(42))
        .execute(&mut *seed)
        .await?;
    sqlx::query(
        "INSERT INTO game_market_offers
           (offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,
            piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,
            held_credit_gold,ended_at_us,end_sequence)
         SELECT v.offer,r.world_id,'oteryn:item.tibia.i3031','definition-r1',v.side::smallint,
                r.account_id,v.owner,v.price,v.amount,v.remaining,1,1+$5::bigint,v.state::smallint,0,0,
                CASE WHEN v.state<>1 THEN 2 END,
                CASE WHEN v.state<>1 THEN nextval('game_market_end_sequence') END
         FROM game_character_roots r
         CROSS JOIN (VALUES ($2::uuid,$1::uuid,1,150,1,0,2),($3::uuid,$4::uuid,2,70,5,4,1))
              v(offer,owner,side,price,amount,remaining,state)
         WHERE r.character_id=$1",
    )
    .bind(uuid(41))
    .bind(uuid(190))
    .bind(uuid(191))
    .bind(uuid(192))
    .bind(LIFETIME_US)
    .execute(&mut *seed)
    .await?;
    sqlx::query(
        "INSERT INTO game_market_settlements
           (transaction_id,offer_id,world_id,actor,account_id,kind,fee,escrow_delta,moved_units,
            occurred_at_us)
         SELECT v.transaction,v.offer,r.world_id,NULL,r.account_id,v.kind::smallint,0,0,1,v.at
         FROM game_character_roots r
         CROSS JOIN (VALUES ($2::uuid,$3::uuid,5,20::bigint),($4::uuid,$5::uuid,2,30::bigint))
              v(transaction,offer,kind,at)
         WHERE r.character_id=$1",
    )
    .bind(uuid(41))
    .bind(uuid(193))
    .bind(uuid(190))
    .bind(uuid(194))
    .bind(uuid(191))
    .execute(&mut *seed)
    .await?;
    sqlx::query("INSERT INTO game_market_history VALUES ($1,$3,$4,1,100,20),($2,$3,$5,1,70,30)")
        .bind(uuid(193))
        .bind(uuid(194))
        .bind(uuid(41))
        .bind(uuid(190))
        .bind(uuid(191))
        .execute(&mut *seed)
        .await?;
    seed.commit().await?;

    let history = h
        .root
        .query_market(
            &authority,
            &h.node,
            fence,
            MarketRequest {
                action: 4,
                definition: 0,
                offer: [0; 16],
                amount: 0,
                price: 0,
                anonymous: false,
                page: 0,
            },
            String::new(),
        )
        .await?;
    let shown: Vec<_> = history
        .iter()
        .map(|(offer, units)| {
            (
                *offer.id.as_bytes(),
                offer.side,
                offer.piece_price,
                *units,
                offer.state,
            )
        })
        .collect();
    let filled = OfferState::Ended(EndState::Filled);
    assert_eq!(
        shown,
        [
            (id(191), Side::Buy, 70, Some(1), filled),
            (id(190), Side::Buy, 100, Some(1), filled),
        ]
    );
    Ok(())
}
