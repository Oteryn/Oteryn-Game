//! Durable facts a quest stage needs before an NPC sells its discounted blessing.
use super::TestResult;
use super::fixture::{Harness, id};
use crate::content::blessing_catalogue::BlessingCatalogue;
use oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback;

/// Regular blessings are sold only in a World with a known PvP mode that allows them.
pub(super) async fn allow_regular_blessings(h: &Harness) -> TestResult {
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
        .bind(id(42).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity)
        VALUES(encode($1,'hex')::uuid,'policy-1',1,20,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'pilgrimage-fixture')")
        .bind(id(42).as_slice()).execute(&h.pool).await?;
    Ok(())
}

/// The gold that every blessing stage among these callbacks charges at this level.
pub(super) fn total_gold<'a>(
    callbacks: impl IntoIterator<Item = &'a RewardCallback>,
    level: u32,
) -> TestResult<u64> {
    let catalogue = BlessingCatalogue::load()?;
    Ok(callbacks
        .into_iter()
        .filter_map(|callback| callback.blessing_purchase.as_ref())
        .filter_map(|terms| {
            catalogue
                .blessings
                .iter()
                .find(|blessing| blessing.service == terms.service)
                .map(|blessing| blessing.price(level) - terms.discount_gold)
        })
        .sum())
}

/// Puts one coin stack into the starter backpack as earlier saved state.
pub(super) async fn seed_purse(
    h: &Harness,
    character: &[u8],
    coin: &str,
    quantity: u32,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        crate::durability::item_fee_burn::test_support::item(72, coin, "definition-r1", quantity),
    ))
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id)
         SELECT character_id,item_instance_id,encode($2,'hex')::uuid,world_id,1,encode($3,'hex')::uuid
         FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid",
    ).bind(character).bind(id(72).as_slice()).bind(id(75).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
