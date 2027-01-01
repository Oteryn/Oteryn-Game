//! A recovery mint can replace only an outstanding item with no surviving issuance.
use super::{CurrentCharacterGameplayFence, DurabilityError, RewardCallback};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RecoverySources {
    skull_item: String,
    offered_track: String,
    claims: std::collections::HashMap<String, Vec<String>>,
}

// Invalid embedded data is a build defect. Never serve a partial catalogue.
#[allow(clippy::expect_used)]
static RECOVERY_SOURCES: std::sync::LazyLock<RecoverySources> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/quests/twenty-miles-recovery.json"
    ))
    .expect("invalid embedded RecoverySources")
});

#[test]
fn loads_recovery_sources() {
    assert!(
        RECOVERY_SOURCES
            .claims
            .contains_key(&RECOVERY_SOURCES.skull_item)
            && RECOVERY_SOURCES
                .claims
                .values()
                .all(|keys| !keys.is_empty())
    );
}

pub(super) async fn missing(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    callback: &RewardCallback,
    item: &str,
) -> Result<bool, DurabilityError> {
    let claims = RECOVERY_SOURCES
        .claims
        .get(item)
        .ok_or(DurabilityError::InvalidStoredState)?;
    let character = fence.character_id.as_bytes().as_slice();

    let recovery = callback
        .key
        .strip_suffix("-after-report")
        .unwrap_or(&callback.key);
    let recovery_keys = [recovery.to_owned(), format!("{recovery}-after-report")];
    // The root lock serializes this Character's reward writers. Lock the exact
    // issued instances too, including those in other players' or Ground custody.
    // Follow quantity transfers in Item Loop receipts, including fresh split
    // instances and merges where the source remains live. Follow only transfers
    // from revisions at or after the issuance entered that particular stack.
    // An instance can be reached at multiple revisions; count its live quantity once.
    // Select live descendants in the CTE, then lock by identity so a concurrent
    // retirement of a selected descendant still refuses this attempt.
    let active: Vec<i64> = sqlx::query_scalar(
        "WITH RECURSIVE issues AS (
           SELECT claimed_transaction_id AS transaction_id FROM game_reward_claims
           WHERE character_id=encode($1,'hex')::uuid AND claim_family='RewardClaim'
             AND claim_production_key=ANY($2::text[])
           UNION
           SELECT mint_transaction_id FROM game_quest_reward_sources
           WHERE character_id=encode($1,'hex')::uuid AND transition_key=ANY($3::text[])
         ), issued_items AS (
           SELECT r.item_instance_id FROM issues JOIN game_reward_claim_mint_receipts r USING(transaction_id)
           WHERE r.character_id=encode($1,'hex')::uuid
           UNION
           SELECT (entry->>'item_instance_id')::uuid
           FROM issues JOIN game_reward_claim_mint_receipts r USING(transaction_id)
           CROSS JOIN LATERAL jsonb_array_elements(r.additional_plan) entry
           WHERE r.character_id=encode($1,'hex')::uuid
         ), lineage(item_instance_id, arrival_revision) AS (
           SELECT i.item_instance_id, 1::numeric FROM issued_items JOIN game_item_instances i USING(item_instance_id)
           WHERE i.definition_production_key=$4
           UNION
           SELECT receiver.item_instance_id, COALESCE(receiver.state_revision_before + 1, 1)
           FROM lineage JOIN game_item_loop_move_lines source USING(item_instance_id)
           JOIN game_item_loop_move_lines receiver
             ON receiver.transaction_id=source.transaction_id
             AND receiver.quantity_after > receiver.quantity_before
           WHERE source.definition_production_key=$4
             AND source.state_revision_before >= lineage.arrival_revision
             AND source.quantity_after < source.quantity_before
         ), surviving AS MATERIALIZED (
           SELECT DISTINCT item_instance_id FROM lineage JOIN game_item_instances USING(item_instance_id)
           WHERE lifecycle=1
         )
         SELECT i.quantity FROM surviving JOIN game_item_instances i USING(item_instance_id)
         ORDER BY i.item_instance_id LIMIT 6 FOR UPDATE OF i",
    )
    .bind(character)
    .bind(claims)
    .bind(&recovery_keys[..])
    .bind(item)
    .fetch_all(&mut **tx)
    .await?;
    let issued: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_reward_claims
         WHERE character_id=encode($1,'hex')::uuid AND claim_family='RewardClaim'
           AND claim_production_key=ANY($2::text[])",
    )
    .bind(character)
    .bind(claims)
    .fetch_one(&mut **tx)
    .await?;
    if item != RECOVERY_SOURCES.skull_item {
        return Ok(issued > 0 && active.is_empty());
    }
    let offered: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid
           AND track_key=$2",
    )
    .bind(character)
    .bind(&RECOVERY_SOURCES.offered_track)
    .fetch_optional(&mut **tx)
    .await?
    .unwrap_or(0);
    Ok(issued - offered > active.iter().sum::<i64>())
}
