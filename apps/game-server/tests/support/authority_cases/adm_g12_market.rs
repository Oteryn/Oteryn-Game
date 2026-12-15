//! Staff cancellation through the native Market settlement writer.
use crate::bestiary_postgres_harness::{
    self as fixture, CHARACTER, Harness, TestResult, WORLD, id,
};
use serde_json::{Value, json};
use sqlx::{Acquire, PgConnection, Row};

const OFFER: u8 = 61;
const OPERATION: u8 = 62;
const HELD_OFFER: u8 = 65;
const SELL_OFFER: u8 = 67;
const SELL_ITEM: u8 = 69;
const BANK_CAP: i64 = 9_000_000_000_000_000;

#[test]
fn adm_g12_market_owner_cancels_and_retains_one_settlement() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let harness = Harness::create(admin, "adm_g12_market", true).await?;
                    let result = exercise(&harness).await;
                    harness.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "Market moderation PostgreSQL thread failed")?
        .map_err(Into::into)
}

async fn exercise(harness: &Harness) -> TestResult {
    let mut db = harness.pool.acquire().await?;
    let private: bool = sqlx::query_scalar(
        "SELECT NOT EXISTS (
            SELECT 1 FROM unnest(ARRAY['public','oteryn_game_runtime','oteryn_game_control',
                                        'oteryn_game_admin_agent','oteryn_game_admin_read']) role_name
            CROSS JOIN unnest(ARRAY[
                'game_market_staff_cancel(uuid,uuid,uuid,bytea,timestamptz,boolean,jsonb)',
                'game_market_write_staff(uuid,uuid,uuid,numeric,numeric,numeric,uuid,smallint,uuid,text,text,smallint,integer,bigint,boolean,integer,bytea,bytea,timestamptz,boolean,jsonb)'
            ]) function_name
            WHERE has_function_privilege(role_name, function_name, 'EXECUTE')
         )",
    )
    .fetch_one(&mut *db)
    .await?;
    assert!(private);

    sqlx::query(
        "INSERT INTO game_market_books VALUES(encode($1,'hex')::uuid, 'oteryn:content.item.vase')",
    )
    .bind(id(WORLD).as_slice())
    .execute(&mut *db)
    .await?;
    seed_offer(&mut db, OFFER, 1, 10).await?;

    let preview = cancel(&mut db, (WORLD, OFFER), 63, 1, "1 minute", true, None).await?;
    let state: (i16, i64, i64) = sqlx::query_as(
        "SELECT state,escrow_gold::bigint,(SELECT count(*) FROM game_market_operations)
         FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid",
    )
    .bind(id(OFFER).as_slice())
    .fetch_one(&mut *db)
    .await?;
    assert_eq!(state, (1, 250, 0));
    assert_eq!(preview["gold_returned"], 250);

    let mut stale = preview.clone();
    stale["remaining"] = json!(9);
    for (world, offer, binding, budget, expected, code) in [
        (WORLD, OFFER, 1, "-1 seconds", None, "OM902"),
        (WORLD, OFFER, 1, "1 minute", Some(&stale), "OM905"),
        (WORLD, OFFER, 0, "1 minute", None, "22023"),
        (WORLD + 1, OFFER, 1, "1 minute", None, "OM901"),
    ] {
        assert_sqlstate(
            cancel(
                &mut db,
                (world, offer),
                OPERATION,
                binding,
                budget,
                false,
                expected,
            )
            .await,
            code,
        )?;
    }

    let mut rolled_back = db.begin().await?;
    let attempted = cancel(
        &mut rolled_back,
        (WORLD, OFFER),
        OPERATION,
        1,
        "1 minute",
        false,
        Some(&preview),
    )
    .await?;
    rolled_back.rollback().await?;

    let committed = cancel(
        &mut db,
        (WORLD, OFFER),
        OPERATION,
        1,
        "1 minute",
        false,
        Some(&preview),
    )
    .await?;
    assert_eq!(committed, attempted);
    let result: oteryn_admin_contracts::MarketCancelResult =
        serde_json::from_value(committed.clone())?;
    assert!(matches!(
        result,
        oteryn_admin_contracts::MarketCancelResult::GoldReturned { gold, .. } if gold.get() == 250
    ));

    let replay = cancel(
        &mut db,
        (WORLD, OFFER),
        OPERATION,
        1,
        "-1 second",
        false,
        Some(&preview),
    )
    .await?;
    assert_eq!(committed, replay);
    assert_sqlstate(
        cancel(
            &mut db,
            (WORLD, OFFER),
            OPERATION,
            2,
            "1 minute",
            false,
            None,
        )
        .await,
        "OM903",
    )?;
    assert_sqlstate(
        cancel(&mut db, (WORLD, OFFER), 64, 1, "1 minute", false, None).await,
        "OM904",
    )?;

    let receipts = sqlx::query(
        "SELECT o.state, bank.balance::bigint,
                e.payload->>'source' source, e.payload->>'admin_operation_id' causation,
                m.transaction_id::text
         FROM game_market_offers o JOIN game_market_settlements s USING(offer_id,world_id)
         JOIN game_market_event_outbox e USING(transaction_id)
         JOIN game_market_operations m USING(transaction_id)
         JOIN game_account_bank_balances bank ON bank.account_id=o.account_id AND bank.world_id=o.world_id
         WHERE o.offer_id=encode($1,'hex')::uuid LIMIT 2",
    )
    .bind(id(OFFER).as_slice())
    .fetch_all(&mut *db)
    .await?;
    assert_eq!(receipts.len(), 1);
    let row = receipts
        .first()
        .ok_or("Market settlement receipt missing")?;
    assert_eq!(row.try_get::<i16, _>("state")?, 3);
    assert_eq!(row.try_get::<i64, _>("balance")?, 250);
    assert_eq!(row.try_get::<String, _>("source")?, "ADMIN");
    assert_eq!(
        row.try_get::<String, _>("causation")?,
        row.try_get::<String, _>("transaction_id")?
    );
    verify_held_and_item_returns(&mut db).await?;
    eprintln!("ADM_G12_MARKET_PG_EXECUTED");
    Ok(())
}

async fn seed_offer(db: &mut PgConnection, offer: u8, side: i16, reservation: i32) -> TestResult {
    sqlx::query(
        "INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,
                  side,account_id,character_id,piece_price,amount,remaining,created_at_us,
                  expires_at_us,state,escrow_gold,held_credit_gold)
         SELECT encode($1,'hex')::uuid,world_id,'oteryn:content.item.vase','r1',$3,
                account_id,character_id,25,10,10,now_us,now_us+2592000000000,1,
                CASE WHEN $3=1 THEN 250 ELSE 0 END,0
         FROM game_character_roots
         CROSS JOIN (SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint now_us) clock
         WHERE character_id=encode($2,'hex')::uuid",
    )
    .bind(id(offer).as_slice())
    .bind(id(CHARACTER).as_slice())
    .bind(side)
    .execute(&mut *db)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_inbox_counters(character_id) VALUES(encode($1,'hex')::uuid)
         ON CONFLICT DO NOTHING",
    )
    .bind(id(CHARACTER).as_slice())
    .execute(&mut *db)
    .await?;
    sqlx::query(
        "UPDATE game_market_offers SET inbox_reservation=$2 WHERE offer_id=encode($1,'hex')::uuid",
    )
    .bind(id(offer).as_slice())
    .bind(reservation)
    .execute(db)
    .await?;
    Ok(())
}

async fn verify_held_and_item_returns(db: &mut PgConnection) -> TestResult {
    seed_offer(db, HELD_OFFER, 1, 10).await?;
    seed_offer(db, SELL_OFFER, 2, 1).await?;
    // Load historical custody fixtures. The staff write runs with all guards enabled.
    let mut fixtures = db.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *fixtures)
        .await?;
    sqlx::query(
        "UPDATE game_account_bank_balances b SET balance=$1::bigint
         FROM game_market_offers o WHERE o.offer_id=encode($2,'hex')::uuid
           AND (b.world_id,b.account_id)=(o.world_id,o.account_id)",
    )
    .bind(BANK_CAP)
    .bind(id(HELD_OFFER).as_slice())
    .execute(&mut *fixtures)
    .await?;
    sqlx::query(
        "WITH stored AS (
            INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
            SELECT encode($2,'hex')::uuid,world_id,'Item',definition_key,definition_revision,10,1,uuidv7()
            FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid
            RETURNING item_instance_id,world_id
         )
         INSERT INTO game_item_market_escrow_locations
         SELECT item_instance_id,world_id,encode($1,'hex')::uuid,1 FROM stored",
    )
    .bind(id(SELL_OFFER).as_slice())
    .bind(id(SELL_ITEM).as_slice())
    .execute(&mut *fixtures)
    .await?;
    fixtures.commit().await?;

    let held: oteryn_admin_contracts::MarketCancelResult = serde_json::from_value(
        cancel(db, (WORLD, HELD_OFFER), 66, 1, "1 minute", false, None).await?,
    )?;
    assert!(matches!(
        held,
        oteryn_admin_contracts::MarketCancelResult::GoldHeld { gold, .. } if gold.get() == 250
    ));
    let held_state: (i16, Option<i16>, i64, i64) = sqlx::query_as(
        "SELECT o.state,o.ended_as,o.held_credit_gold::bigint,b.balance::bigint
         FROM game_market_offers o JOIN game_account_bank_balances b USING (world_id,account_id)
         WHERE o.offer_id=encode($1,'hex')::uuid",
    )
    .bind(id(HELD_OFFER).as_slice())
    .fetch_one(&mut *db)
    .await?;
    assert_eq!(held_state, (5, Some(3), 250, BANK_CAP));

    let items: oteryn_admin_contracts::MarketCancelResult = serde_json::from_value(
        cancel(db, (WORLD, SELL_OFFER), 68, 1, "1 minute", false, None).await?,
    )?;
    assert!(matches!(
        items,
        oteryn_admin_contracts::MarketCancelResult::ItemsReturned { item_units, .. }
            if item_units.get() == 10
    ));
    let inbox: (i64, i64) = sqlx::query_as(
        "SELECT i.quantity,c.market_reserved FROM game_item_character_inbox_locations l
         JOIN game_item_instances i USING (item_instance_id,world_id)
         JOIN game_character_inbox_counters c USING (character_id)
         WHERE l.item_instance_id=encode($1,'hex')::uuid AND l.character_id=encode($2,'hex')::uuid",
    )
    .bind(id(SELL_ITEM).as_slice())
    .bind(id(CHARACTER).as_slice())
    .fetch_one(&mut *db)
    .await?;
    assert_eq!(inbox, (10, 0));
    Ok(())
}

async fn cancel(
    db: &mut PgConnection,
    (world, offer): (u8, u8),
    operation: u8,
    binding: u8,
    budget: &str,
    dry_run: bool,
    expected: Option<&Value>,
) -> Result<Value, sqlx::Error> {
    // Zero represents a malformed empty binding in the invalid-input case.
    let digest = if binding == 0 {
        vec![]
    } else {
        vec![binding; 32]
    };
    sqlx::query_scalar(
        "SELECT game_market_staff_cancel(
            encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,
            clock_timestamp()+$5::text::interval,$6,$7)",
    )
    .bind(id(world).as_slice())
    .bind(id(offer).as_slice())
    .bind(id(operation).as_slice())
    .bind(digest)
    .bind(budget)
    .bind(dry_run)
    .bind(expected)
    .fetch_one(db)
    .await
}

fn assert_sqlstate(result: Result<Value, sqlx::Error>, expected: &str) -> TestResult {
    match result {
        Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some(expected) => Ok(()),
        other => Err(format!("expected {expected}, received {other:?}").into()),
    }
}
