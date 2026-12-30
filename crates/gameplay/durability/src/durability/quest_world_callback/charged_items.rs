//! The mint's deadline is immutable. A renewal is an extension for one item,
//! and is only possible while that same locked instance is still charged.
use super::DurabilityError;
use sqlx::{Postgres, Transaction};

#[derive(serde::Deserialize)]
pub(crate) struct Charge {
    pub recipe: String,
    pub source: String,
    pub output: String,
    target: String,
    lifetime_ms: i64,
}
pub(crate) static CHARGE: std::sync::LazyLock<Option<Charge>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/r4_secret_library_charge.json"
    ))
    .ok()
});

pub(crate) async fn start(
    tx: &mut Transaction<'_, Postgres>,
    charge: &Charge,
    transaction: &str,
    digest: &[u8],
) -> Result<(), DurabilityError> {
    let rows=sqlx::query("INSERT INTO game_spell_item_temporal_schedules(
 item_instance_id,source_transaction_id,source_ordinal,duration_millis,expires_at_unix_ms,
 definition_family,definition_production_key,definition_revision,content_digest,target_family,target_production_key,target_revision)
 SELECT i.item_instance_id,r.transaction_id,1,$2,r.occurred_at+$2,i.definition_family,i.definition_production_key,
 i.definition_revision_ref,$3,'Item',$4,'definition-r1'
 FROM game_item_craft_records r JOIN game_item_instances i ON i.minted_transaction_id=r.transaction_id
 WHERE r.transaction_id=$1::uuid AND r.recipe=$5 AND i.definition_production_key=$6 AND i.quantity=1")
 .bind(transaction).bind(charge.lifetime_ms).bind(digest).bind(&charge.target).bind(&charge.recipe).bind(&charge.output)
 .execute(&mut **tx).await?;
    if rows.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(())
}

pub(crate) async fn live(
    tx: &mut Transaction<'_, Postgres>,
    item: &str,
) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT FROM game_spell_item_temporal_schedules p
 JOIN game_item_instances i USING(item_instance_id)
 WHERE i.item_instance_id=$1::uuid AND i.lifecycle=1 AND i.quantity=1
 AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)
 = (p.definition_family,p.definition_production_key,p.definition_revision)
 AND NOT EXISTS (SELECT FROM game_spell_item_temporal_receipts d WHERE d.item_instance_id=i.item_instance_id)
 AND (p.expires_at_unix_ms>extract(epoch FROM clock_timestamp())*1000
 OR EXISTS(SELECT FROM game_quest_passage_windows w WHERE w.world_id=i.world_id
 AND w.transition_key='charge/'||i.item_instance_id::text AND w.expires_ms>extract(epoch FROM clock_timestamp())*1000)))")
 .bind(item).fetch_one(&mut **tx).await?)
}
