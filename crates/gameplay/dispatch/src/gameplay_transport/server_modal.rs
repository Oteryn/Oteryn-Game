//! Connection-owned dialogs; rule callbacks use their existing fenced owners.
use super::{ComposedFreshAdmission, capabilities::OfferedCapability, connection::AdmittedSession};
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::server_modal::BedUseError;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::server_modal::motd;
use oteryn_gameplay_dispatch_core::gameplay_transport::server_modal::warning as package_warning;
use oteryn_gameplay_dispatch_store::gameplay_transport::server_modal::store as package_store;
use oteryn_protocol_oteryn::server_modal::CAPABILITY_SERVER_MODAL_V1;
use oteryn_protocol_oteryn::server_modal::input::{
    CAPABILITY_SERVER_MODAL_INPUT_V1, decode_answer_selected,
};

use oteryn_gameplay_dispatch_core::gameplay_transport::server_modal::owner;
#[path = "server_modal/rules.rs"]
mod rules;
#[cfg(test)]
pub(super) use owner::ModalHub;

pub(super) fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    base.iter()
        .copied()
        .filter(|entry| available || entry.id != CAPABILITY_SERVER_MODAL_V1)
        .collect()
}
pub(super) fn offer_bed_receipt(offered: Vec<OfferedCapability>) -> Vec<OfferedCapability> {
    super::capabilities::retain_receipt_offer(
        offered,
        oteryn_protocol_oteryn::server_modal::CAPABILITY_BED_RECEIPT_V1,
        CAPABILITY_SERVER_MODAL_V1,
    )
}

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    fn modal_store(&self) -> Hosted<'_, 'a, 'f, 's, Self> {
        Hosted {
            owners: self,
            host: self,
        }
    }

    async fn bed_receipt(
        &self,
        admitted: AdmittedSession,
        key: oteryn_protocol_oteryn::command_receipt::ReceiptKey,
    ) -> Option<ServerModalOutcome> {
        use super::weapon_proficiency_receipt::{house_origin, receipt_controller_current};
        use crate::foundation::{CommandId, CommandRef, GameSessionId};
        use oteryn_protocol_oteryn::server_modal::BedReceiptReply;

        let fence = admitted.item_fence?;
        let transport = admitted.controller?.transport;
        if !receipt_controller_current(self, admitted).await {
            return None;
        }
        let original = CommandRef::new(
            GameSessionId::decode(key.original_session.as_bytes()).ok()?,
            CommandId::new(key.original_command_id.get()).ok()?,
        );
        let stamp = self
            .root
            .read_bed_sleep_receipt(
                self.character,
                self.holder,
                fence,
                house_origin(admitted, &fence),
                transport,
                original,
            )
            .await
            .ok()?;
        if !receipt_controller_current(self, admitted).await {
            return None;
        }
        let reply = stamp.map_or(BedReceiptReply::NotFound, |slept_at_ms| {
            BedReceiptReply::Committed { slept_at_ms }
        });
        Some(ServerModalOutcome::Reply(reply.encode()))
    }

    pub(super) async fn server_modal_page(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        kind: u32,
        payload: &[u8],
    ) -> Option<ServerModalOutcome> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_SERVER_MODAL_V1)
        {
            return None;
        }
        use oteryn_protocol_oteryn::server_modal as wire;
        if kind == wire::COMMAND_TYPE_SERVER_MODAL_QUERY
            && let Some(key) = wire::decode_bed_receipt_query(payload)
        {
            if !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_BED_RECEIPT_V1)
            {
                return None;
            }
            return self.bed_receipt(admitted, key).await;
        }
        if kind == oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_SERVER_MODAL_ANSWER
            && let (Some(fence), Ok(id)) = (
                admitted.item_fence,
                crate::foundation::CommandId::new(command_id),
            )
            && self
                .states
                .command_ingress
                .store_purchase_owner(
                    crate::foundation::CommandRef::new(admitted.game_session_id, id),
                    fence,
                    kind,
                    payload,
                )
                .is_some()
        {
            return Some(ServerModalOutcome::Receipt(
                super::store::execute_purchase(self, admitted, command_id, kind, payload, None)
                    .await,
            ));
        }
        let runtime = self.runtime.lock().await;
        if !actor_is_current(&runtime, admitted) {
            return None;
        }
        if let Some(fence) = admitted.item_fence {
            self.states
                .server_modals
                .release_unreachable_beds(&runtime, fence.runtime_scope);
        }
        let root = self.states.server_messages.connection_root(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        )?;
        drop(runtime);
        if admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::server_modal::CAPABILITY_SERVER_MODAL_DEFAULTS_V1)
        {
            self.states.server_modals.select_defaults(root)?;
        }
        let original_payload = payload;
        // Capability 490: dialogs carry their input block and an answer carries its value,
        // which is checked against the pending dialog before the V1 answer reaches its owner.
        let answer;
        let payload = if admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_SERVER_MODAL_INPUT_V1)
        {
            self.states.server_modals.select_input(root)?;
            if kind == oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_SERVER_MODAL_ANSWER {
                let input = decode_answer_selected(true, payload).ok()?;
                self.states.server_modals.check_answer_input(root, &input)?;
                answer = input.answer.encode().ok()?;
                answer.as_slice()
            } else {
                payload
            }
        } else {
            payload
        };
        if kind == oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_SERVER_MODAL_QUERY
            && oteryn_protocol_oteryn::server_modal::decode_query(payload).is_ok()
        {
            package_warning::offer(self, admitted, root).await;
        }
        if kind == oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION {
            return package_store::start(&self.modal_store(), admitted, root, payload).await;
        }
        if kind == oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_SERVER_MODAL_ANSWER
            && let Some(reply) = package_store::answer(
                &self.modal_store(),
                admitted,
                root,
                command_id,
                payload,
                original_payload,
            )
            .await
        {
            return Some(reply);
        }
        if kind == oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_SERVER_MODAL_ANSWER
            && let Some(reply) = rules::answer(self, admitted, root, command_id, payload).await
        {
            return reply;
        }
        self.states
            .server_modals
            .execute(root, kind, payload, None)
            .map(ServerModalOutcome::Reply)
    }
}
macro_rules! authority_methods {
    () => {
        fn server_modal_available(&self) -> bool {
            false
        }
        fn server_modal_login_notice(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
        ) -> impl std::future::Future<Output = ()> {
            async {}
        }
        fn server_modal_dialog_is_pending(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _dialog_id: u32,
        ) -> bool {
            false
        }
        fn server_modal_execute(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _command_id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<
            Output = Option<$crate::gameplay_transport::server_modal::ServerModalOutcome>,
        > {
            async { None }
        }
        fn server_modal_offer_bed(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _command_id: u64,
            _target: oteryn_protocol_oteryn::world_object::UseTarget,
            _resolved: Option<$crate::gameplay_transport::item_view::ItemKey>,
        ) -> impl std::future::Future<
            Output = Result<
                Option<$crate::gameplay_transport::connection::UseOutcome>,
                $crate::gameplay_transport::server_modal::BedUseError,
            >,
        > {
            async { Ok(None) }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn server_modal_available(&self) -> bool {
            self.active_generation
                .and_then(|active| active.native_gameplay())
                .is_some()
        }
        async fn server_modal_login_notice(&self, admitted: connection::AdmittedSession) {
            self.queue_login_notice(admitted);
            self.push_boosted_lines(admitted.game_session_id).await;
        }
        fn server_modal_dialog_is_pending(
            &self,
            admitted: connection::AdmittedSession,
            dialog_id: u32,
        ) -> bool {
            self.server_modal_dialog_pending(admitted, dialog_id)
        }
        async fn server_modal_execute(
            &self,
            admitted: connection::AdmittedSession,
            command_id: u64,
            kind: u32,
            payload: &[u8],
        ) -> Option<server_modal::ServerModalOutcome> {
            self.server_modal_page(admitted, command_id, kind, payload)
                .await
        }
        async fn server_modal_offer_bed(
            &self,
            admitted: connection::AdmittedSession,
            command_id: u64,
            target: oteryn_protocol_oteryn::world_object::UseTarget,
            resolved: Option<$crate::gameplay_transport::item_view::ItemKey>,
        ) -> Result<Option<connection::UseOutcome>, server_modal::BedUseError> {
            self.offer_bed_modal(admitted, command_id, target, resolved)
                .await
        }
    };
}
pub(super) use composed_methods;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::server_modal::ServerModalOutcome;

use oteryn_gameplay_dispatch_core::gameplay_transport::server_modal::actor_is_current;
