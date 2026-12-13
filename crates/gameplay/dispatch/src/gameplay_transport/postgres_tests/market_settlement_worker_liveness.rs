use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{TestResult, prepare_current_session};
use crate::foundation::WorldId;
use sqlx::types::Uuid;

#[test]
fn market_settlement_worker_parks_unpayable_credit_and_expires_successor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "market_settlement_liveness", true, false)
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
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let world_uuid = Uuid::from_bytes(*world.as_bytes());
    let parked = Uuid::from_bytes(id(189));
    let valid = Uuid::from_bytes(id(190));
    let retained_credit = u64::MAX.to_string();
    // The bank headroom guard counts every held market credit of an account, so an
    // unpayable parked credit freezes its own account's bank. Park it on a peer
    // account; the successor proves the worker queue is not blocked behind it.
    sqlx::query(
        "INSERT INTO game_character_account_guards(account_id) VALUES(encode($1,'hex')::uuid)",
    )
    .bind(id(191).as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name) SELECT encode($2,'hex')::uuid,encode($3,'hex')::uuid,world_id,lifecycle,1,profile_revision,ruleset_revision,content_revision,starter_template_revision,'Parked Peer' FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).bind(id(192).as_slice()).bind(id(191).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_market_books VALUES ($1,'oteryn:item.tibia.i3031')")
        .bind(world_uuid)
        .execute(&h.pool)
        .await?;
    sqlx::query(
        "INSERT INTO game_market_offers
           (offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,
            piece_price,amount,remaining,created_at_us,expires_at_us,state,ended_as,escrow_gold,
            held_credit_gold,ended_at_us,end_sequence)
         VALUES ($1,$2,'oteryn:item.tibia.i3031','definition-r1',1,$3,$4,100,1,1,
                 1,2592000000001,5,4,0,$5::text::numeric,2,nextval('game_market_end_sequence'))",
    )
    .bind(parked)
    .bind(world_uuid)
    .bind(Uuid::from_bytes(id(191)))
    .bind(Uuid::from_bytes(id(192)))
    .bind(&retained_credit)
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_market_offers
           (offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,
            piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold)
         VALUES ($1,$2,'oteryn:item.tibia.i3031','definition-r1',1,$3,$4,100,1,1,
                 2,2592000000002,1,100,0)",
    ).bind(valid).bind(world_uuid).bind(Uuid::from_bytes(id(40))).bind(Uuid::from_bytes(id(41)))
        .execute(&h.pool).await?;

    assert!(h.root.advance_market(&authority, &h.node, world).await?);
    for _ in 0..3 {
        assert!(!h.root.advance_market(&authority, &h.node, world).await?);
    }
    let rows: Vec<(Uuid, i16, String)> = sqlx::query_as(
        "SELECT offer_id,state,held_credit_gold::text FROM game_market_offers
         WHERE offer_id IN ($1,$2) ORDER BY expires_at_us,offer_id",
    )
    .bind(parked)
    .bind(valid)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        rows,
        [(parked, 5, retained_credit), (valid, 4, "0".to_owned())]
    );
    let (receipts, expiry_receipts): (i64, i64) = sqlx::query_as(
        "SELECT count(*),count(*) FILTER (WHERE transaction_id=game_market_identity($1,'expire'))
         FROM game_market_operations WHERE world_id=$2",
    )
    .bind(valid)
    .bind(world_uuid)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        (receipts, expiry_receipts),
        (1, 1),
        "only the successor may post a settlement"
    );
    let balance: i64 = sqlx::query_scalar(
        "SELECT balance FROM game_account_bank_balances WHERE account_id=$1 AND world_id=$2",
    )
    .bind(Uuid::from_bytes(id(40)))
    .bind(world_uuid)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(balance, 100);
    Ok(())
}
