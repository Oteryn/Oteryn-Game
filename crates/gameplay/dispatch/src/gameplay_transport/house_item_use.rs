//! The House item use of `oteryn-gameplay-dispatch-house`, and the House map that players see.
use super::connection::{AdmittedSession, UseCommand, UseOutcome};
use super::item_view::{ItemKey, SessionItemView};
use super::world_map::{MapUpdate, MapViewError, SessionMapView};
use super::{ComposedFreshAdmission, WriteState};
use crate::durability::consume_transform::{ConsumeTransformRequest, ConsumeTransformResult};
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::world_object::UseIntent;

#[cfg(test)]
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

    pub(super) async fn observe_house_item_map(
        &self,
        admitted: AdmittedSession,
        view: &mut SessionMapView,
        items: &mut SessionItemView,
    ) -> Option<Result<Option<MapUpdate>, MapViewError>> {
        self.house()
            .observe_house_item_map(admitted, view, items)
            .await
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
