//! Compatibility for once-only letters that used to be collected separately.
//! A character with the old leaf can still retrieve its missing letter. A
//! character with the old letter can collect the bag without a second copy.
use super::RewardClaimMintRequest;
use crate::domain::CharacterId;
use sqlx::{Postgres, Transaction};
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    claim: String,
    previous_item: String,
    letter: String,
    standalone: String,
}

#[allow(clippy::expect_used)]
static BUNDLES: LazyLock<Vec<Bundle>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/interactions/bundled-letters.json"
    ))
    .expect("invalid bundled letter data")
});

pub(in crate::durability) async fn allows_standalone(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    callback: &str,
) -> Result<bool, sqlx::Error> {
    let Some(rule) = BUNDLES.iter().find(|row| row.standalone == callback) else {
        return Ok(true);
    };
    sqlx::query_scalar(
        "SELECT EXISTS(
        SELECT 1 FROM game_reward_claims c
        JOIN game_reward_claim_mint_receipts r ON r.transaction_id=c.claimed_transaction_id
        JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id
        WHERE c.character_id=encode($1,'hex')::uuid AND c.claim_family='RewardClaim'
        AND c.claim_production_key=$2 AND r.character_id=c.character_id
        AND r.claim_production_key=c.claim_production_key AND r.contents_capacity IS NULL
        AND i.definition_production_key=$3)",
    )
    .bind(character.as_bytes().as_slice())
    .bind(&rule.claim)
    .bind(&rule.previous_item)
    .fetch_one(&mut **tx)
    .await
}

pub(super) async fn omit_delivered(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    request: &mut RewardClaimMintRequest,
) -> Result<bool, sqlx::Error> {
    let Some(rule) = BUNDLES
        .iter()
        .find(|row| row.claim == request.claim.production_key)
    else {
        return Ok(false);
    };
    let Some(index) = request
        .contents
        .iter()
        .position(|item| item.item.definition.production_key == rule.letter && item.text.is_some())
    else {
        return Ok(false);
    };
    let claimed: bool = sqlx::query_scalar(
        "SELECT EXISTS(
        SELECT 1 FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid
        AND claim_family='RewardClaim' AND claim_production_key=$2)",
    )
    .bind(character.as_bytes().as_slice())
    .bind(&rule.standalone)
    .fetch_one(&mut **tx)
    .await?;
    if claimed {
        request.contents.remove(index);
    }
    Ok(claimed)
}
