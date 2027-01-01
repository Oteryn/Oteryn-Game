//! A quest purchase shares its Character successor with the QuestState receipt.
use super::*;
use crate::durability::npc_trade::PURCHASE_RULES;
use crate::durability::quest_state::{
    QuestCause, QuestTransitionRequest, authored_admission, persist, storage::request_binding,
};
use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue, QuestTrackChange, QuestTransition, npc_rules,
    reward_callbacks::RewardCallback,
};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Clone)]
pub struct QuestBlessingOffer {
    pub catalogue: Arc<QuestStateCatalogue>,
    pub transition: String,
    pub price: u64,
}

impl QuestBlessingOffer {
    pub(super) fn callback(&self) -> Option<&RewardCallback> {
        self.catalogue
            .authored_bindings()?
            .reward_callbacks()
            .find(|callback| {
                callback.key == self.transition && callback.blessing_purchase.is_some()
            })
    }
}

/// The regular quote is still authoritative, including its level curve.
pub fn quest_blessing_price(regular: u64, discount: u64) -> Option<u64> {
    regular.checked_sub(discount).filter(|&price| price > 0)
}

pub(super) struct Stage<'a> {
    pub(super) callback: &'a RewardCallback,
    transition: &'a QuestTransition,
    pin: String,
    hash: [u8; 32],
    changes: Vec<QuestTrackChange>,
}

impl<'a> Stage<'a> {
    pub(super) async fn plan(
        tx: &mut Type2Transaction<'_>,
        fence: &CurrentCharacterGameplayFence,
        request: &NpcPurchaseRequest,
        offer: &'a QuestBlessingOffer,
        level: u32,
        content_revision: &str,
    ) -> Result<Option<Self>, DurabilityError> {
        let catalogue = &offer.catalogue;
        let Some(callback) = offer.callback() else {
            return Ok(None);
        };
        let Some(terms) = &callback.blessing_purchase else {
            return Ok(None);
        };
        let Some(transition) = catalogue.transition(&offer.transition) else {
            return Ok(None);
        };
        if catalogue.content_revision() != content_revision
            || !matches!(request.service, PurchaseService::Blessing(_))
            || request.service.key() != terms.service
            || request.service.key() == PURCHASE_RULES.henricus_service
            || request.npc_key != callback.npc
            || callback
                .minimum_level
                .is_some_and(|minimum| level < minimum)
            || !authored_admission::permits_level(catalogue, &callback.quest, i64::from(level))
        {
            return Ok(None);
        }
        let id = fence.character_id.as_bytes().as_slice();
        if !authored_admission::prerequisites_hold(tx, id, catalogue, &callback.quest).await? {
            return Ok(None);
        }
        let [storage] = callback.storage.as_slice() else {
            return Ok(None);
        };
        let track = &storage.track;
        let state = sqlx::query(
            "SELECT s.pinned_content_revision, s.definition_hash, t.value
             FROM game_character_quest_states s
             JOIN game_character_quest_tracks t USING(character_id, quest_key)
             WHERE s.character_id=encode($1,'hex')::uuid AND s.quest_key=$2
               AND t.track_key=$3 AND s.completed_character_revision IS NULL",
        )
        .bind(id)
        .bind(&callback.quest)
        .bind(track)
        .fetch_optional(&mut ***tx)
        .await?;
        let Some(state) = state else { return Ok(None) };
        let hash: [u8; 32] = state
            .try_get::<Vec<u8>, _>("definition_hash")?
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        if catalogue.definition_hash(&callback.quest) != Some(hash)
            && npc_rules::legacy_defaults(catalogue, &callback.quest, &hash).is_none()
        {
            return Ok(None);
        }
        let stored = BTreeMap::from([(track.clone(), state.try_get("value")?)]);
        let Ok(changes) = catalogue.evaluate(transition, &stored, 0) else {
            return Ok(None);
        };
        Ok(Some(Self {
            callback,
            transition,
            hash,
            changes,
            pin: state.try_get("pinned_content_revision")?,
        }))
    }

    pub(super) async fn persist(
        self,
        tx: &mut Type2Transaction<'_>,
        fence: &CurrentCharacterGameplayFence,
        command: CommandRef,
    ) -> Result<(), DurabilityError> {
        let request = QuestTransitionRequest {
            transition_key: self.transition.key.clone(),
            cause: QuestCause::Command(command),
        };
        persist::persist_at_successor(
            tx,
            persist::QuestWrite {
                character: fence.character_id,
                root_revision: fence.expected_character_revision.get(),
                request: &request,
                transition: self.transition,
                pin: &self.pin,
                hash: &self.hash,
                changes: &self.changes,
                binding: &request_binding(fence.character_id, &request),
                state_exists: true,
            },
        )
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::quest_blessing_price;

    #[test]
    fn quest_blessing_quote_keeps_the_level_curve_and_refuses_zero_or_underflow() {
        assert_eq!(quest_blessing_price(2_000, 1_000), Some(1_000));
        assert_eq!(quest_blessing_price(2_200, 1_000), Some(1_200));
        assert_eq!(quest_blessing_price(1_000, 1_000), None);
        assert_eq!(quest_blessing_price(999, 1_000), None);
    }
}
