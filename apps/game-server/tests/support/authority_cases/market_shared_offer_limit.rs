//! MARKET0-RL-01: a Character has 100 open offers in the item book and the coin book together.
use crate::foundation::WorldId;
use crate::item_transfer_postgres_cases::{
    CHARACTER, Harness, SESSION, TestResult, WORLD, configured_admin, debug, fence, id, runtime,
};
use oteryn_protocol_oteryn::coin_market::Request;
use sqlx::types::Uuid;

const SWORD: &str = "fixture:npc.sword";

fn uuid(seed: u8) -> Uuid {
    Uuid::from_bytes(id(seed))
}

#[test]
fn market_offer_limit_counts_both_books_on_both_placement_paths() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            (|| {
                runtime()?.block_on(async move {
                    let harness = Harness::create(admin, "market_shared_limit").await?;
                    let result = exercise(&harness).await;
                    harness.cleanup().await?;
                    result
                })
            })()
            .map_err(|error: Box<dyn std::error::Error>| error.to_string())
        })?
        .join()
        .map_err(|_| "shared offer limit scenario panicked")??;
    Ok(())
}

/// Leaves the Character with `items` open item offers and `coins` open coin offers.
async fn open_offers(h: &Harness, items: i32, coins: i32) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    for table in ["game_market_offers", "game_coin_market_offers"] {
        sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {table}")))
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("INSERT INTO game_market_books VALUES($1,$2) ON CONFLICT DO NOTHING")
        .bind(uuid(WORLD))
        .bind(SWORD)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,side,
            account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,state,
            escrow_gold,held_credit_gold)
         SELECT game_character_uuid_v7(),world_id,$2,'definition-r1',1,account_id,character_id,
            1,1,1,us,us+2592000000000,1,1,0
         FROM game_character_roots, generate_series(1,$3),
            (SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint AS us) clock
         WHERE character_id=$1",
    )
    .bind(uuid(CHARACTER))
    .bind(SWORD)
    .bind(items)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_coin_market_offers(offer_id,world_id,account_id,character_id,side,amount,
            remaining,price,held_gold,state)
         SELECT game_character_uuid_v7(),world_id,account_id,character_id,1,1,1,1,1,1
         FROM game_character_roots, generate_series(1,$2) WHERE character_id=$1",
    )
    .bind(uuid(CHARACTER))
    .bind(coins)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let coins = h
        .root
        .coin_owner(&authority, &h.node, world, Some(fence()?))?;
    // The Character owns no gold: a placement below the limit stops at the bank instead.
    for (step, items, coin_offers, limited) in [(0_u8, 60, 39, false), (1, 60, 40, true)] {
        open_offers(h, items, coin_offers).await?;
        let offer = uuid(120 + step);
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        let item: Vec<u8> = sqlx::query_scalar(
            "SELECT game_market_write($1,$2,$3,1::numeric,1::numeric,$7::text::numeric,
               $4,1::smallint,$5,$6,'definition-r1',1::smallint,1,1::bigint,false,1,
               sha256('shared-limit'),decode(repeat('01',32),'hex'))",
        )
        .bind(uuid(WORLD))
        .bind(uuid(CHARACTER))
        .bind(uuid(SESSION))
        .bind(uuid(130 + step))
        .bind(offer)
        .bind(SWORD)
        .bind((76 + u64::from(step)).to_string())
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        assert_eq!(
            item.first() == Some(&5),
            limited,
            "item book, step {step}: {item:02x?}"
        );
        let coin = coins
            .prepare(Request {
                action: 4,
                amount: 1,
                price: 1,
                operation: id(140 + step),
                ..Request::default()
            })
            .await?;
        assert_eq!(
            coin["result"],
            if limited {
                "offer_limit"
            } else {
                "insufficient_gold"
            },
            "coin book, step {step}"
        );
    }
    Ok(())
}
