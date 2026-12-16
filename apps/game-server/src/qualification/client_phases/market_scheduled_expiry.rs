//! Opening bank fixture for the E06 settlement journey.
use super::*;
use sqlx::PgConnection;

// Gold is an allowed starting fixture. Seed the opening Bank deposit chain
// before the first placement. Every debit and return after it is native.
pub(super) async fn seed_gold(clients: &SeamClients<'_>) -> TestResult {
    if bank_balance(clients, 1).await? != 0 {
        return Ok(());
    }
    let mut db = PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    let disposable: bool = sqlx::query_scalar(
        "SELECT current_database()='oteryn_node_boot' AND session_user='oteryn_node_boot_admin'",
    )
    .fetch_one(&mut *tx)
    .await?;
    if !disposable {
        return Err("E06 needs the disposable World database for opening bank gold".into());
    }
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "WITH deposit AS (
           INSERT INTO game_account_bank_operations
             (operation_occurrence_id, transaction_id, event_id, kind, request_binding,
              acting_character_id, account_id, world_id, channel_id, runtime_scope_ownership_generation,
              amount, outcome, occurred_at, envelope_sha256, committed_at,
              planned_platinum_item_instance_id, planned_gold_item_instance_id, backpack_item_instance_id)
           VALUES(uuidv7(), uuidv7(), uuidv7(), 1, sha256('E06 opening bank gold'),
                  encode($1,'hex')::uuid, $2::uuid, encode($3,'hex')::uuid, encode($4,'hex')::uuid, $5::text::numeric,
                  10000, 0, 1, sha256('E06 opening bank gold'), 0, uuidv7(), uuidv7(), uuidv7())
           RETURNING transaction_id, account_id, world_id, acting_character_id, amount
         ), entry AS (
           INSERT INTO game_account_bank_entries
             (entry_id, transaction_id, account_id, world_id, kind, amount, balance_before, balance_after, acting_character_id)
           SELECT uuidv7(), transaction_id, account_id, world_id, 1, amount, 0, amount, acting_character_id
             FROM deposit RETURNING entry_id, account_id, world_id, balance_after
         )
         INSERT INTO game_account_bank_balances(account_id, world_id, balance, last_entry_id)
          SELECT account_id, world_id, balance_after, entry_id FROM entry",
    )
    .bind(clients.characters[1].as_slice())
    .bind(&clients.accounts[1])
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(clients.scope_generation.to_string())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
