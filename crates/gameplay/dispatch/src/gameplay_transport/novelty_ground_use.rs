//! Both a base-map handle and a WorldObject point at the same immutable placement.
//! Materialization preserves the complete stack at its source until Ground USE commits.
use super::*;
use crate::foundation::{CommandId, CommandRef};
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{
    MapHandleTarget, MapViewSource, resolve_map_handle, resolve_map_target,
};
use oteryn_protocol_oteryn::world_object::{UseTarget, encode_item_use_intent};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_map_consumable(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        if intent.use_with.is_some()
            || intent.use_with_position.is_some()
            || intent.use_with_map_item.is_some()
        {
            return Ok(None);
        }
        let Some(map) = self.bundle_map() else {
            return Ok(None);
        };
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(None);
        };
        let Some(fence) = command.item_fence else {
            return Ok(None);
        };
        let (key, pos, seconds) = {
            let runtime = self.runtime.lock().await;
            let facts = map.facts.pinned();
            let visible = MapViewSource {
                overlay: &map.overlay,
                facts: &facts,
                content_generation: runtime.content_pin().client_artifact_digest(),
                reset_epoch: self.reset_epoch,
            };
            let (key, pos, ordinal) = match (&intent.target, source) {
                (UseTarget::WorldObject(target), _) => {
                    let Ok(t) = resolve_map_target(&visible, target, |_| None::<()>) else {
                        return Ok(None);
                    };
                    (t.placement_key, t.pos, t.ordinal)
                }
                (UseTarget::Item(_), Some(item @ ItemKey::MapBase { .. })) => {
                    let Ok(MapHandleTarget::Base {
                        placement_key,
                        pos,
                        ordinal,
                    }) = resolve_map_handle(&visible, item)
                    else {
                        return Ok(None);
                    };
                    (placement_key, pos, ordinal)
                }
                _ => return Ok(None),
            };
            let Some(tile) = map.overlay.base().tile(pos.x, pos.y, pos.floor) else {
                return Ok(None);
            };
            let Some((id, _)) = tile
                .ids()
                .iter()
                .zip(tile.depths())
                .filter(|(_, depth)| **depth == 0)
                .nth(usize::from(ordinal))
            else {
                return Ok(None);
            };
            let Some(entry) = map.facts.base_entry(pos, ordinal, *id) else {
                return Ok(None);
            };
            if entry.bound || !entry.pickupable || map.facts.house_id(pos).is_some() {
                return Ok(None);
            }
            let Some(policy) = native.item_policy_for_source_id(u32::from(entry.appearance_id))
            else {
                return Ok(None);
            };
            let def = &policy.record().production_definition;
            let used = crate::durability::item_mint::TypedDefinitionRef {
                family: def.family.clone(),
                production_key: def.production_key.clone(),
                revision_ref: def.revision_ref.clone(),
            };
            let seconds = oteryn_gameplay_items::novelty_items::ground_food(native, &used)
                .map(|(duration, _)| duration);
            if seconds.is_none()
                && !oteryn_gameplay_items::novelty_items::is_map_consumable(&used.production_key)
            {
                return Ok(None);
            };
            (
                ItemKey::MapBase {
                    bundle_digest: map.overlay.base().digest(),
                    placement_key: key,
                    reset_epoch: self.reset_epoch,
                },
                pos,
                seconds,
            )
        };
        let permit = self.optional_spell_lane_permit().await.ok_or(())?;
        let command_ref = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(|_| ())?,
        );
        let wire = encode_item_use_intent(intent).map_err(|_| ())?;
        if let Some(receipt) = self
            .root
            .read_consume_transform_receipt(self.character, fence, command_ref, wire.clone())
            .await
            .map_err(|_| ())?
        {
            let pending = self
                .states
                .spell_states
                .lock()
                .await
                .pending_item_effects
                .iter()
                .find(|memo| memo.actor == actor && memo.request.command == command_ref)
                .map(|memo| memo.request.clone());
            return match pending {
                Some(request) => self
                    .finish_novelty_item(actor, &request, receipt)
                    .await
                    .map(Some),
                None => Ok(Some(outcome(receipt.disposition))),
            };
        }
        {
            let (runtime, states) = super::super::lock_runtime_and_spell_states(
                &self.runtime,
                &self.states.spell_states,
            )
            .await;
            let Some(state) = states.get(&runtime, actor, command.game_session_id) else {
                return Ok(Some(UseOutcome::rejected()));
            };
            if seconds.is_some_and(|seconds| state.after_food(seconds, self.owner_ms()).is_none()) {
                return Ok(Some(outcome(UseDisposition::Full)));
            }
        }
        let source = match oteryn_gameplay_dispatch_movement::gameplay_transport::loop_move::map_pickup::food::materialize(
            &self.movement(), actor, command, key, &permit).await {
            Ok(id) => id,
            Err(reason) => return Ok(Some(outcome(reason))),
        };
        let request = ConsumeTransformRequest {
            command: command_ref,
            source,
            target: None,
            intent: wire,
        };
        let result = self
            .items()
            .use_ground_event_item_at(actor, command, intent, &request, &permit, Some(pos))
            .await?;
        Ok(Some(
            result.unwrap_or_else(|| outcome(UseDisposition::StaleState)),
        ))
    }
}
