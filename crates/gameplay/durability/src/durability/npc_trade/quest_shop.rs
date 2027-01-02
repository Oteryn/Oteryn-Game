//! Source shop requirements are reread under the existing Character root lock.
use super::*;
use oteryn_gameplay_content::content::{
    ProjectV2DefinitionRef, ProjectV2Family, ProjectV2ServiceOfferDirection,
    npc_catalogue::quest_shops,
};
use std::collections::{BTreeMap, btree_map::Entry};

async fn track_value(
    tx: &mut Type2Transaction<'_>,
    character: CharacterId,
    quest: &str,
    track: &str,
) -> std::result::Result<Option<i64>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks \
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND track_key=$3",
    )
    .bind(character.as_bytes().as_slice())
    .bind(quest)
    .bind(track)
    .fetch_optional(&mut ***tx)
    .await
}

pub(super) async fn permitted(
    tx: &mut Type2Transaction<'_>,
    character: CharacterId,
    request: &NpcTradeRequest,
) -> std::result::Result<bool, sqlx::Error> {
    match quest_shops::settlement::gate(&request.cause.npc_key) {
        Ok(Some(rule))
            if track_value(tx, character, rule.quest, rule.track)
                .await?
                .is_none_or(|value| value < rule.minimum) =>
        {
            return Ok(false);
        }
        Err(_) => return Ok(false),
        _ => {}
    }
    if let Some((quest, track)) = quest_shops::ordinary_requirement(&request.cause.npc_key)
        && track_value(tx, character, quest, track).await?
            != Some(quest_shops::ORDINARY_UNLOCK_VALUE)
    {
        return Ok(false);
    }
    let direction = match request.cause.side {
        NpcTradeSide::Buy => ProjectV2ServiceOfferDirection::SellToPlayer,
        // These exchanges have their own pinned source and custody guards.
        NpcTradeSide::Exchange => {
            return Ok(is_fixed_exchange(&request.cause.npc_key));
        }
        NpcTradeSide::Sell => ProjectV2ServiceOfferDirection::BuyFromPlayer,
    };
    let item = ProjectV2DefinitionRef {
        family: ProjectV2Family::Item,
        key: request.item.definition.production_key.clone(),
        revision: request.item.definition.revision_ref.clone(),
    };
    if direction == ProjectV2ServiceOfferDirection::BuyFromPlayer {
        match quest_shops::sales::matching(&request.cause.npc_key, &item.key) {
            Err(_) => return Ok(false),
            Ok(Some(sale)) => {
                let rule = &sale.requirement;
                let rank = track_value(tx, character, &rule.quest, &rule.track).await?;
                if !sale.eligible(rank) {
                    return Ok(false);
                }
            }
            Ok(None) => {}
        }
    }
    let offer = match quest_shops::shops().and_then(|shops| {
        quest_shops::required(
            shops,
            &request.cause.npc_key,
            &item,
            direction,
            request.unit_price,
            request.offer_count,
        )
    }) {
        Ok(None) => return Ok(true),
        Ok(Some(offer)) => offer,
        Err(_) => return Ok(false),
    };
    if offer.single_purchase && !first_purchase(tx, character, request).await? {
        return Ok(false);
    }
    let mut values = BTreeMap::new();
    let conditions = offer.prices.iter().flat_map(|price| &price.requirements);
    for requirement in offer.requirements.iter().chain(conditions) {
        let key = (requirement.quest.as_str(), requirement.track.as_str());
        if let Entry::Vacant(slot) = values.entry(key) {
            slot.insert(track_value(tx, character, key.0, key.1).await?);
        }
    }
    // The price that the window showed is charged only while the tracks still name it.
    let current = quest_shops::price(offer, |requirement| {
        let key = (requirement.quest.as_str(), requirement.track.as_str());
        values.get(&key).copied().flatten()
    });
    Ok(current == Some(request.unit_price))
}

// The caller checks command replay first and holds the Character root through
// debit, item mint and trade receipt. A second session cannot pass this read.
async fn first_purchase(
    tx: &mut Type2Transaction<'_>,
    character: CharacterId,
    request: &NpcTradeRequest,
) -> std::result::Result<bool, sqlx::Error> {
    if request.quantity != 1 || request.offer_count != 1 || request.cause.side != NpcTradeSide::Buy
    {
        return Ok(false);
    }
    sqlx::query_scalar(
        "SELECT NOT EXISTS (SELECT 1 FROM game_npc_trades
         WHERE character_id = encode($1,'hex')::uuid AND npc_key = $2
           AND item_definition_production_key = $3 AND side = $4)",
    )
    .bind(character.as_bytes().as_slice())
    .bind(&request.cause.npc_key)
    .bind(&request.item.definition.production_key)
    .bind(i64::from(request.cause.side.code()))
    .fetch_one(&mut ***tx)
    .await
}
