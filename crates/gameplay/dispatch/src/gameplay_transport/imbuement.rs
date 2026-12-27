//! Registers the imbuing of `oteryn-gameplay-dispatch-progression`. The use of a shrine of the
//! map stays here.
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, UseCommand, UseOutcome};
use super::item_ref_admission::pinned_index;
use super::item_view::{ItemKey, SessionItemView};
use crate::foundation::ExactActorRef;
use crate::map::view;
pub use oteryn_gameplay_dispatch_progression::gameplay_transport::imbuement::ImbuementReply;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::imbuement::{
    IMBUEMENT_ITEM_LOST_ACK, IMBUEMENT_LOST_ACK, IMBUEMENT_WRITE_CHECKOUT_BARRIER,
};
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::imbuement::{
    allowance, shrine_picker_reply,
};
use oteryn_gameplay_dispatch_progression::gameplay_transport::imbuement::{
    imbuement_actor, is_shrine,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, WorldObjectTarget};

macro_rules! authority_methods {
    () => {
        fn imbuement_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
            _views: Option<&$crate::gameplay_transport::item_view::SessionItemView>,
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::imbuement::ImbuementReply>
        {
            async { $crate::gameplay_transport::imbuement::ImbuementReply::Rejected }
        }

        fn use_imbuing_shrine(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
        ) -> impl std::future::Future<
            Output = Option<$crate::gameplay_transport::connection::UseOutcome>,
        > {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn imbuement_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
            views: Option<&item_view::SessionItemView>,
        ) -> imbuement::ImbuementReply {
            self.imbuement_wire(admitted, id, kind, payload, views)
                .await
        }

        async fn use_imbuing_shrine(
            &self,
            admitted: connection::AdmittedSession,
            target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
        ) -> Option<connection::UseOutcome> {
            self.imbuing_shrine_use(admitted, target).await
        }
    };
}
pub(super) use composed_methods;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn imbuing_shrine_use(
        &self,
        admitted: AdmittedSession,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        use super::world_map::{MapViewSource, resolve_map_target};
        let mut runtime = self.runtime.lock().await;
        let actor = imbuement_actor(&runtime, admitted)?;
        let index = pinned_index(&runtime, self.active_generation)?;
        let at = super::bundle_map_position::bundle_map_position(
            &mut runtime,
            self.movement_cells(),
            actor,
        )?;
        let facts = at.map.facts.pinned();
        let source = MapViewSource {
            overlay: &at.map.overlay,
            facts: &facts,
            content_generation: at.content_generation,
            reset_epoch: self.reset_epoch,
        };
        let resolved = resolve_map_target(&source, target, |_| None::<()>).ok()?;
        let tile = view::compose_tile(source.overlay, &facts, resolved.pos).ok()??;
        if !tile.entries.iter().any(|entry| {
            entry.source.key() == view::MapEntryKey::Base(resolved.placement_key)
                && is_shrine(index, entry.facts.definition)
        }) {
            return None;
        }
        let floor = i16::from(resolved.pos.floor);
        let reachable = at.at.floor == floor
            && at.at.x.abs_diff(i32::from(resolved.pos.x)) <= 1
            && at.at.y.abs_diff(i32::from(resolved.pos.y)) <= 1;
        let refusal_detail = oteryn_protocol_oteryn::refusal_detail::RefusalDetail::of_floors(
            i32::from(at.at.floor),
            i32::from(floor),
        );
        drop(runtime);
        Some(UseOutcome {
            disposition: if reachable {
                self.progression().shrine_knowledge(admitted).await
            } else {
                UseDisposition::TooFar
            },
            refusal_detail,
            ..UseOutcome::rejected()
        })
    }

    pub(super) async fn use_imbuement_item_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        self.progression()
            .use_imbuement_item_impl(actor, command, intent, source, target)
            .await
    }

    pub(super) async fn imbuement_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
        views: Option<&SessionItemView>,
    ) -> ImbuementReply {
        self.progression()
            .imbuement_wire(admitted, id, kind, payload, views)
            .await
    }
}
