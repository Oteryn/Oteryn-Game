//! Core part of `gameplay_transport::item_craft::planting`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::consume_transform::ConsumeTransformResult;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_items::novelty_items::NoveltyEffects;

impl AdmissionOwners<'_, '_, '_> {
    /// The donor's text and effect. The text of a pot that needs no water has no receipt.
    pub async fn show_watering(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        result: &ConsumeTransformResult,
    ) -> Result<(), ()> {
        if let Some(text) = result
            .effects
            .get("refusal")
            .and_then(serde_json::Value::as_str)
        {
            self.states.chat.push_quest_feedback(session, text);
        }
        if !result.fresh || result.disposition != UseDisposition::Committed {
            return Ok(());
        }
        let effects: NoveltyEffects =
            serde_json::from_value(result.effects.clone()).map_err(|_| ())?;
        let (runtime, mut states) = crate::gameplay_transport::lock_runtime_and_spell_states(
            &self.runtime,
            &self.states.spell_states,
        )
        .await;
        if let Some(pot) = &effects.ground {
            let at = MovementLocalPosition {
                x: pot.x,
                y: pot.y,
                floor: pot.floor,
            };
            states.publish_novelty_visuals(&runtime, actor, at, &effects);
        }
        self.states
            .chat
            .publish_item_speech(&runtime, actor, session, &effects);
        Ok(())
    }
}
