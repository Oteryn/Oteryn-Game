//! The first Carlos food sale advances the existing tutorial in the trade transaction.
use super::{QuestCause, QuestTransitionRequest, persist};
use crate::domain::CharacterId;
use crate::durability::DurabilityError;
use crate::durability::npc_trade::{NpcTradeRequest, NpcTradeSide};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTrackChange, QuestTransition,
};
use sqlx::Row;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/npcs/carlos-trade.json"),
    npc: Key,
    greeting: Key,
    transition: Key,
);

pub const NPC: &str = PROFILE.npc;
pub const GREETING: &str = PROFILE.greeting;
const TRANSITION: &str = PROFILE.transition;

pub fn is_food_sale(request: &NpcTradeRequest) -> bool {
    let item = &request.item.definition;
    request.cause.npc_key == NPC
        && request.cause.side == NpcTradeSide::Sell
        && request.unit_price == FOOD_SALE.price
        && request.offer_count == 1
        && item.family == "Item"
        && item.revision_ref == "definition-r1"
        && FOOD_SALE.items.contains(&item.production_key.as_str())
}

/// The trade writer holds the current Character item fence and has persisted the
/// sale. An error rolls both it and the quest successor back.
pub(in crate::durability) async fn advance(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    sale: &NpcTradeRequest,
) -> Result<(), DurabilityError> {
    let state = sqlx::query(
        "SELECT c.character_revision::text, s.pinned_content_revision, s.definition_hash
         FROM game_character_roots c
         JOIN game_character_quest_states s USING(character_id)
         JOIN game_character_quest_tracks t USING(character_id,quest_key)
         WHERE c.character_id=encode($1,'hex')::uuid AND s.quest_key=$2
           AND t.track_key=$3 AND t.value=6 AND s.completed_character_revision IS NULL",
    )
    .bind(character.as_bytes().as_slice())
    .bind(FOOD_SALE.quest)
    .bind(GREETING)
    .fetch_optional(&mut **tx)
    .await?;
    let Some(state) = state else { return Ok(()) };
    let revision: String = state.try_get("character_revision")?;
    let pin: String = state.try_get("pinned_content_revision")?;
    let hash: Vec<u8> = state.try_get("definition_hash")?;
    let request = QuestTransitionRequest {
        transition_key: TRANSITION.to_owned(),
        cause: QuestCause::Command(sale.command),
    };
    let transition = QuestTransition {
        key: request.transition_key.clone(),
        quest: FOOD_SALE.quest.to_owned(),
        effects: vec![QuestEffect {
            track: GREETING.to_owned(),
            from: QuestComparison::Eq(FOOD_SALE.before),
            effect: QuestEffectKind::Set(FOOD_SALE.after),
        }],
        completes: false,
        experience: None,
        world_change: None,
    };
    persist::persist(
        tx,
        persist::QuestWrite {
            character,
            root_revision: revision
                .parse()
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            request: &request,
            transition: &transition,
            pin: &pin,
            hash: hash
                .as_slice()
                .try_into()
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            changes: &[QuestTrackChange {
                track: GREETING.to_owned(),
                before: FOOD_SALE.before,
                after: FOOD_SALE.after,
            }],
            binding: &super::request_binding(character, &request),
            state_exists: true,
        },
    )
    .await?;
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FoodSale {
    quest: &'static str,
    before: i64,
    after: i64,
    items: [&'static str; 2],
    price: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static FOOD_SALE: std::sync::LazyLock<FoodSale> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/npcs/carlos-food.json"
    ))
    .expect("invalid npcs/carlos-food.json")
});

#[test]
fn loads_food_sale() {
    assert!(FOOD_SALE.price > 0 && FOOD_SALE.items[0] != FOOD_SALE.items[1]);
}
