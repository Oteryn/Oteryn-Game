use super::{TestResult, fixture::id};
use crate::foundation::{CommandRef, GameSessionId};
use sqlx::PgPool;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Value {
    pub backpack: (i64, i64),
    pub layout: serde_json::Value,
    pub receipt_count: i64,
    pub conserved: (i64, serde_json::Value),
}

pub(super) async fn value(pool: &PgPool, item: &str) -> TestResult<Value> {
    // All live instances in the isolated database include goods held in escrow.
    // NPC shops have no stock or wallet rows. Their side of the exchange is
    // recorded as burns and mints in game_npc_trade_lines.
    let (backpack_gold, backpack_units, layout, receipt_count, conserved_gold, conserved_units) = sqlx::query_as(
        "WITH live AS (
        SELECT item_instance_id, definition_production_key AS key, quantity,
               game_item_coin_worth(definition_production_key) AS worth
        FROM game_item_instances WHERE lifecycle = 1
    ), pack AS (
        SELECT l.*, placement_ordinal FROM live l JOIN game_item_container_entries USING (item_instance_id)
        WHERE parent_item_instance_id = encode($1,'hex')::uuid
    ), trade AS (
        SELECT l.*, i.definition_production_key AS key
        FROM game_npc_trade_lines l JOIN game_item_instances i USING (item_instance_id)
    ), item_balance AS (
        SELECT key, sum(units) AS units FROM (
            SELECT key, quantity AS units FROM live WHERE worth IS NULL
            UNION ALL
            SELECT definition_key, quantity FROM game_character_stash_balances
            UNION ALL
            SELECT key, quantity_before - quantity_after FROM trade WHERE coin_worth IS NULL
        ) AS holdings GROUP BY key HAVING sum(units) <> 0
    )
    SELECT
        COALESCE((SELECT sum(quantity * worth) FROM pack), 0)::bigint,
        COALESCE((SELECT sum(quantity) FROM pack WHERE key = $2), 0)::bigint,
        COALESCE((SELECT jsonb_agg(to_jsonb(pack) ORDER BY placement_ordinal) FROM pack), '[]'::jsonb),
        (SELECT count(*) FROM game_npc_trades),
        (COALESCE((SELECT sum(quantity * worth) FROM live), 0)
         + COALESCE((SELECT sum(balance) FROM game_account_bank_balances), 0)
         + COALESCE((SELECT sum(balance) FROM game_guild_bank_balances), 0)
         + COALESCE((SELECT sum(escrow_gold) FROM game_market_offers), 0)
         + COALESCE((SELECT sum(amount) FROM game_bazaar_gold_holds), 0)
         + COALESCE((SELECT sum(held_gold) FROM game_coin_market_offers), 0)
         + COALESCE((SELECT sum(held_gold) FROM game_coin_operations), 0)
         + COALESCE((SELECT sum(coin_worth * (quantity_before - quantity_after)) FROM trade), 0)
         + COALESCE((SELECT sum(bank_debit_gold_units) FROM game_npc_trades), 0))::bigint,
        COALESCE((SELECT jsonb_object_agg(key, units) FROM item_balance), '{}'::jsonb)",
    )
    .bind(id(70).as_slice())
    .bind(item)
    .fetch_one(pool)
    .await?;
    Ok(Value {
        backpack: (backpack_gold, backpack_units),
        layout,
        receipt_count,
        conserved: (conserved_gold, conserved_units),
    })
}

pub(super) async fn trade_effects(pool: &PgPool) -> TestResult<serde_json::Value> {
    // The database belongs to this scenario, so include rows outside the
    // original command and dead instances that a second effect could leave.
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_object(
            'receipts', (SELECT jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t)) FROM game_npc_trades t),
            'settlement_lines', (SELECT jsonb_agg(to_jsonb(t) ORDER BY to_jsonb(t)) FROM game_npc_trade_lines t),
            'items', (SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id) FROM game_item_instances i),
            'gold_movements', (SELECT jsonb_agg(to_jsonb(g) ORDER BY id) FROM game_gold_movements g),
            'bank_balances', (SELECT jsonb_agg(to_jsonb(b) ORDER BY to_jsonb(b)) FROM game_account_bank_balances b)
        )",
    )
    .fetch_one(pool)
    .await?)
}

pub(super) async fn audit_outbox(pool: &PgPool) -> TestResult<Vec<serde_json::Value>> {
    // The isolated database has only this scenario's character. Read the whole
    // outbox so orphan events and events for retired items are included.
    Ok(
        sqlx::query_scalar("SELECT to_jsonb(a) FROM game_item_audit_outbox a ORDER BY event_id")
            .fetch_all(pool)
            .await?,
    )
}

pub(super) async fn assert_trade_audit(
    pool: &PgPool,
    reference: CommandRef,
) -> TestResult<Vec<serde_json::Value>> {
    let expected = sqlx::query_scalar(
        "SELECT to_jsonb(a) FROM game_item_audit_outbox a
         JOIN game_npc_trades t USING (event_id, transaction_id, item_instance_id, occurred_at, envelope_sha256)
         WHERE t.game_session_id = encode($1,'hex')::uuid AND t.command_id = $2
           AND a.transaction_ordinal = 1 AND a.transaction_count = 1
           AND a.envelope_sha256 = sha256(a.envelope)",
    )
    .bind(reference.game_session_id().as_bytes().as_slice())
    .bind(i64::try_from(reference.command_id().get())?)
    .fetch_all(pool)
    .await?;
    assert_eq!(
        expected.len(),
        1,
        "shop commit needs one matching audit event"
    );
    assert_eq!(
        audit_outbox(pool).await?,
        expected,
        "unexpected shop audit rows"
    );
    Ok(expected)
}

pub(super) async fn reconnect_attempt(
    pool: &PgPool,
    session: GameSessionId,
    transport: [u8; 16],
) -> TestResult<(Option<Vec<u8>>, i16, bool)> {
    Ok(sqlx::query_as(
        "SELECT prepared_attempt_ref, attempt_count,
                EXISTS (SELECT 1 FROM game_durability_transport_ref_reservations
                        WHERE transport_ref = $2)
         FROM game_durability_reconnect_sessions WHERE game_session_id = encode($1,'hex')::uuid",
    )
    .bind(session.as_bytes().as_slice())
    .bind(transport.as_slice())
    .fetch_one(pool)
    .await?)
}

type Receipt = (i16, i64, i64, i64, i64, String);

pub(super) async fn receipts(pool: &PgPool, reference: CommandRef) -> TestResult<Vec<Receipt>> {
    Ok(sqlx::query_as(
        "SELECT side, quantity, unit_price, total_gold_units, bank_debit_gold_units, npc_key
     FROM game_npc_trades
     WHERE game_session_id = encode($1,'hex')::uuid AND command_id = $2",
    )
    .bind(reference.game_session_id().as_bytes().as_slice())
    .bind(i64::try_from(reference.command_id().get())?)
    .fetch_all(pool)
    .await?)
}

pub(super) async fn set_level_one(pool: &PgPool) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let updated = sqlx::query(
    "UPDATE game_character_progression_state SET level = 1 WHERE character_id = encode($1,'hex')::uuid",
)
.bind(id(41).as_slice())
.execute(&mut *tx)
.await?;
    assert_eq!(updated.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}
