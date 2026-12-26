//! The House item use of `oteryn-gameplay-dispatch-house`, and the House map that players see.
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, UseCommand, UseOutcome};
use super::item_view::{ItemKey, SessionItemView};
use super::session_ingress::WriteState;
use super::world_map::{HouseMapEntry, MapUpdate, MapViewError, MapViewSource, SessionMapView};
use crate::durability::consume_transform::{
    ConsumeTransformRequest, ConsumeTransformResult, HouseActionContext,
};
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::world_object::UseIntent;

pub(super) use oteryn_gameplay_dispatch_house::gameplay_transport::house_item_use::*;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "house_item_use/presentation.rs"]
mod presentation;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_house_event_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, WriteState> {
        self.house()
            .use_house_event_item(actor, command, intent, source)
            .await
    }

    /// The existing domain-17 planner reads actual HouseInterior custody; Channel
    /// Ground overlays and their mutation eligibility are not imported into it.
    /// As for the Channel map, a busy holder is waited for outside the lane: the first
    /// snapshot fails closed, a live poll keeps its cursors and reports "unchanged".
    pub(super) async fn observe_house_item_map(
        &self,
        admitted: AdmittedSession,
        view: &mut SessionMapView,
        items: &mut SessionItemView,
    ) -> Option<Result<Option<MapUpdate>, MapViewError>> {
        use super::house_query::host::{AdmissionRefusal, AdmissionRetryBudget};
        let initial = view.awaiting_snapshot();
        let retry = if initial {
            AdmissionRetryBudget::for_initial_read(self.root)
        } else {
            AdmissionRetryBudget::for_command(self.root)
        };
        loop {
            let attempt = super::house_query::host::without_holder_wait(async {
                Ok(self
                    .observe_house_item_map_in_lane(admitted, view, items)
                    .await)
            })
            .await;
            match attempt {
                Ok(update) => return update,
                Err(_) => {
                    if !retry
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        return if initial { None } else { Some(Ok(None)) };
                    }
                }
            }
        }
    }

    async fn observe_house_item_map_in_lane(
        &self,
        admitted: AdmittedSession,
        view: &mut SessionMapView,
        items: &mut SessionItemView,
    ) -> Option<Result<Option<MapUpdate>, MapViewError>> {
        let actor = admitted.runtime_actor?;
        let fence = admitted.item_fence?;
        // A busy holder flags the attempt, which `observe_house_item_map` repeats.
        let _lane = super::house_query::host::flag_lane_checkout(
            self.try_spell_lane_permit().await.checkout_outcome(),
        )?;
        let (context, content_generation, index) = {
            let runtime = self.runtime.lock().await;
            (
                HouseActionContext::from_native_owner(
                    &runtime,
                    actor,
                    admitted.game_session_id,
                    fence,
                )
                .ok()?,
                runtime.content_pin().client_artifact_digest(),
                super::house_query::host::pinned_index(&runtime, self.active_generation)?,
            )
        };
        if !self
            .root
            .settle_house_timed_decorations(self.holder, fence, context.house().clone())
            .await
            .map_err(super::house_query::host::flag_checkout)
            .ok()?
        {
            return None;
        }
        let at = context.position();
        let map = self.bundle_map()?;
        let snapshot = self
            .root
            .read_house_action_items(self.holder, context.clone())
            .await
            .map_err(super::house_query::host::flag_checkout)
            .ok()??;
        // The custody read can wait while a remote assignment changes generations.
        // Re-prove the named-House owner before exposing its historical items.
        if !self
            .root
            .house_action_current(self.holder, &context)
            .await
            .map_err(super::house_query::host::flag_checkout)
            .ok()?
        {
            return None;
        }
        {
            let runtime = self.runtime.lock().await;
            let current = HouseActionContext::from_native_owner(
                &runtime,
                actor,
                admitted.game_session_id,
                fence,
            )
            .ok()?;
            if current.position() != at
                || super::house_query::host::pinned_index(&runtime, self.active_generation)
                    .is_none()
            {
                return None;
            }
        }
        let native = self.active_generation?.native_gameplay()?;
        let mut entries = Vec::with_capacity(snapshot.items.len());
        for item in snapshot.items {
            let [x, y, floor] =
                HouseActionContext::decode_spatial_position(&item.spatial_position)?;
            let position = crate::map::overlay::TilePos {
                x: u16::try_from(x).ok()?,
                y: u16::try_from(y).ok()?,
                floor: i8::try_from(floor).ok()?.checked_neg()?,
            };
            let reference = super::house_query::host::definition_ref(index, &item.definition)?;
            entries.push(HouseMapEntry {
                position,
                item: item.item_instance_id,
                ordinal: item.stack_ordinal,
                facts: crate::map::view::EntryFacts {
                    definition: oteryn_protocol_oteryn::world_map::MapDefinition::Item(reference),
                    terrain_kind: None,
                    appearance_id: crate::map::view::appearance_id(
                        &item.definition.production_key,
                        None,
                    ),
                    blocks_projectile: house_item_blocks_projectile(
                        native,
                        &item.definition.production_key,
                    ),
                    pickupable: false,
                    bound: false,
                    count: item.quantity,
                    sub_type: item.key_number,
                },
            });
        }
        let Some(base_changes) = self
            .house_base_decoration_facts_checked(&context, map.overlay.base().digest())
            .await
            .map_err(super::house_query::host::flag_checkout)
            .ok()?
        else {
            // Access changed while the player was inside. Publish no House map update.
            return Some(Ok(None));
        };
        let base_facts = map.facts.base_only();
        let facts = super::house_query::host::DecoratedFacts {
            base: &base_facts,
            changes: &base_changes,
        };
        let source = MapViewSource {
            overlay: &map.overlay,
            facts: &facts,
            content_generation,
            reset_epoch: self.reset_epoch,
        };
        let actor = oteryn_protocol_oteryn::world_spatial::ActorPosition {
            x: at[0],
            y: at[1],
            floor: i16::try_from(at[2]).ok()?.checked_neg()?,
        };
        Some(view.update_house(items, &source, actor, &entries))
    }

    pub(super) async fn finish_house_clue(
        &self,
        actor: ExactActorRef,
        request: &ConsumeTransformRequest,
        result: &ConsumeTransformResult,
    ) -> Result<(), ()> {
        self.house().finish_house_clue(actor, request, result).await
    }

    pub(super) async fn publish_resumed_house_clues(&self, admitted: &AdmittedSession) {
        self.house().publish_resumed_house_clues(admitted).await;
    }
}
