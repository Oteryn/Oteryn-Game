//! Part of `gameplay_transport::quest_tool_use::carried_demand`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::consume_transform::ConsumeTransformRequest;
use crate::durability::consume_transform::carried_demand::{DEMONS_LULLABY, DemandAction};
use crate::foundation::{CommandId, CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, encode_item_use_intent,
};

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn use_carried_demand(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        let (Some(fence), Some(native)) = (
            command.item_fence,
            self.active_generation
                .and_then(|active| active.native_gameplay()),
        ) else {
            return Ok(None);
        };
        if !matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        ) || intent.use_with.is_some()
            || intent.use_with_position.is_some()
        {
            return Ok(None);
        }
        let source = match source {
            Some(ItemKey::Instance(id)) => id,
            _ => [0; 16],
        };
        let target = match (intent.use_with_map_item.as_ref(), target) {
            (None, _) if source != [0; 16] => None,
            (Some(MapUseTarget::Item(_)), Some(ItemKey::Instance(id))) if source != id => Some(id),
            _ => return Ok(None),
        };
        if target.is_none()
            && oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::rules_out(
                command,
                Some(ItemKey::Instance(source)),
                |definition| {
                    definition.production_key
                        == format!("oteryn:item.tibia.i{}", DEMONS_LULLABY.item)
                },
            )
        {
            return Ok(None);
        }
        let permit = self.host.spell_lane_permit().await.map_err(|_| ())?;
        let _revision = self.revision_sequencer.acquire(fence.character_id).await;
        let inventory = self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await
            // Nothing is written yet: a busy holder repeats the command, any other failed
            // read is an ordinary refusal.
            .map_err(|error| {
                if let crate::durability::item_use::ItemUseError::Unavailable(error) = error {
                    oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                }
            })?;
        let key = format!("oteryn:item.tibia.i{}", DEMONS_LULLABY.item);
        let is_infant = |id| {
            inventory
                .backpack
                .iter()
                .flat_map(|bag| bag.entries.iter())
                .chain(inventory.nested.iter().map(|(_, entry)| entry))
                .any(|entry| {
                    entry.item.item_instance_id == id && entry.item.definition.production_key == key
                })
        };
        let (source, action) = match target {
            None if is_infant(source) => (source, DemandAction::Inspect),
            Some(target) if is_infant(target) => (source, DemandAction::Offer { infant: target }),
            Some(target) if is_infant(source) => (target, DemandAction::Offer { infant: source }),
            _ => return Ok(None),
        };
        {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, command.game_session_id)
                || !runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || !self
                    .states
                    .player_trades
                    .physical_service(command.game_session_id)
            {
                return Ok(Some(UseOutcome::rejected()));
            }
        }
        let request = ConsumeTransformRequest {
            command: CommandRef::new(
                command.game_session_id,
                CommandId::new(command.command_id).map_err(|_| ())?,
            ),
            source,
            target: None,
            intent: encode_item_use_intent(intent).map_err(|_| ())?,
        };
        let content = NativeItemWeights(native).with_wheel(self.premium_coordinator);
        let outcome = self
            .root
            .use_carried_demand(
                &permit,
                self.character,
                self.holder,
                fence,
                request,
                native,
                &content,
                &DEMONS_LULLABY,
                action,
            )
            .await
            .map_err(|_| ())?;
        let Some(outcome) = outcome else {
            return Ok(None);
        };
        if let Some(speech) = outcome.effects["speech"].as_str() {
            self.states.chat.publish_quest_speech(
                &*self.runtime.lock().await,
                actor,
                command.game_session_id,
                speech,
            );
        }
        if outcome.disposition == UseDisposition::Committed {
            self.host.schedule_quest_refresh(command.game_session_id);
        }
        Ok(Some(UseOutcome {
            disposition: outcome.disposition,
            ..UseOutcome::rejected()
        }))
    }
}
