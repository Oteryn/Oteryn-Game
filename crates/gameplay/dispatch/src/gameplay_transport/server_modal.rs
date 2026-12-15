//! Connection-owned dialogs; rule callbacks use their existing fenced owners.
use super::{ComposedFreshAdmission, capabilities::OfferedCapability, connection::AdmittedSession};
use super::{connection::UseOutcome, item_view::ItemKey, world_map};
use crate::map::view::{self, MapEntryKey};
use oteryn_protocol_oteryn::server_modal::input::{
    CAPABILITY_SERVER_MODAL_INPUT_V1, decode_answer_selected,
};
use oteryn_protocol_oteryn::server_modal::{CAPABILITY_SERVER_MODAL_V1, Dialog};
use oteryn_protocol_oteryn::world_object::UseDisposition;
#[path = "server_modal/motd.rs"]
pub(super) mod motd;

#[path = "server_modal/owner.rs"]
mod owner;
#[path = "server_modal/rules.rs"]
mod rules;
#[path = "server_modal/store.rs"]
pub(super) mod store;
#[path = "server_modal/warning.rs"]
mod warning;
pub(super) use owner::ModalHub;

/// An uncertain rule commit must not become a refusal or a successful answer.
pub enum ServerModalOutcome {
    Reply(Vec<u8>),
    LoggedOut(Vec<u8>),
    Unavailable,
    Receipt(super::ReceiptOutcome<(oteryn_protocol_oteryn::CommandStatus, Vec<u8>)>),
}

/// A bundle binding failure requires a wire resync before another command can run.
#[derive(Debug)]
pub enum BedUseError {
    Resync,
    Refused(oteryn_protocol_oteryn::world_object::UseDisposition),
    Unavailable,
}

impl From<crate::durability::DurabilityError> for BedUseError {
    fn from(_: crate::durability::DurabilityError) -> Self {
        Self::Unavailable
    }
}

fn actor_is_current(
    runtime: &crate::foundation::ChannelRuntimeV1,
    admitted: AdmittedSession,
) -> bool {
    if super::battle_instinct_status::actor_is_current(runtime, admitted) {
        return true;
    }
    let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
        return false;
    };
    runtime.binding().world_id() == admitted.world_id
        && runtime.binding().channel_id() == Some(admitted.channel_id)
        && runtime.owner_fence().is_ok()
        && fence.game_session_id == admitted.game_session_id
        && fence.connection_generation.get() == admitted.continuity.connection_generation
        && crate::durability::consume_transform::HouseActionContext::from_native_owner(
            runtime,
            actor,
            admitted.game_session_id,
            fence,
        )
        .is_ok()
}

pub(super) fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    base.iter()
        .copied()
        .filter(|entry| available || entry.id != CAPABILITY_SERVER_MODAL_V1)
        .collect()
}
pub(super) fn offer_bed_receipt(
    offered: Vec<OfferedCapability>,
) -> Vec<OfferedCapability> {
    super::capabilities::retain_receipt_offer(
        offered, oteryn_protocol_oteryn::server_modal::CAPABILITY_BED_RECEIPT_V1,
        CAPABILITY_SERVER_MODAL_V1,
    )
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn queue_login_notice(&self, admitted: AdmittedSession) {
        if self.server_motd.is_empty()
            || !admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_SERVER_MODAL_V1)
        {
            return;
        }
        if let Some(root) = self.states.server_messages.connection_root(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ) && let Some(dialog) = motd::dialog(self.server_motd)
        {
            self.states.server_modals.queue_login_notice(root, dialog);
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
        let stamp = self.root.read_bed_sleep_receipt(
            self.character, self.holder, fence, house_origin(admitted, &fence), transport, original,
        ).await.ok()?;
        if !receipt_controller_current(self, admitted).await {
            return None;
        }
        let reply = stamp.map_or(BedReceiptReply::NotFound, |slept_at_ms| {
            BedReceiptReply::Committed { slept_at_ms }
        });
        Some(ServerModalOutcome::Reply(reply.encode()))
    }

    pub(super) fn server_modal_dialog_pending(&self, admitted: AdmittedSession, dialog_id: u32) -> bool {
        self.states.server_messages.connection_root(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ).is_some_and(|root| self.states.server_modals.pending_dialog(root, dialog_id))
    }

    pub(super) async fn read_training_book(
        &self,
        admitted: AdmittedSession,
        item: ItemKey,
    ) -> Option<UseOutcome> {
        if !matches!(item, ItemKey::MapBase { .. })
            || !admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_SERVER_MODAL_V1)
        {
            return None;
        }
        let actor = admitted.runtime_actor?;
        let mut runtime = self.runtime.lock().await;
        if !actor_is_current(&runtime, admitted) {
            return None;
        }
        let at = super::bundle_map_position(&mut runtime, self.movement_cells(), actor)?;
        let facts = at.map.facts.pinned();
        let source = world_map::MapViewSource {
            overlay: &at.map.overlay,
            facts: &facts,
            content_generation: at.content_generation,
            reset_epoch: self.reset_epoch,
        };
        let world_map::MapHandleTarget::Base {
            pos, placement_key, ..
        } = world_map::resolve_map_handle(&source, item).ok()?
        else {
            return None;
        };
        let player = world_map::tile_pos(at.at)?;
        if player.floor != pos.floor || player.x.abs_diff(pos.x).max(player.y.abs_diff(pos.y)) > 1 {
            return None;
        }
        let tile = view::compose_tile(source.overlay, source.facts, pos).ok()??;
        let entry = view::cut_indices(tile.entries.len())
            .0
            .map(|index| &tile.entries[index])
            .find(|entry| entry.source.key() == MapEntryKey::Base(placement_key))?;
        let text = world_map::training_book_text(&facts, entry)?;
        let root = self.states.server_messages.connection_root(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        )?;
        self.states.server_modals.offer_reading(
            root,
            Dialog {
                id: 1,
                title: world_map::TRAINING_BOOK_HEADING
                    .trim_end_matches(':')
                    .into(),
                message: text.into(),
                choices: Vec::new(),
                buttons: vec![(1, "Close".into())],
                default_button: Some(1),
                cancel_button: Some(1),
                image: None,
            },
        )?;
        Some(UseOutcome {
            disposition: UseDisposition::Committed,
            ..UseOutcome::rejected()
        })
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
            if !admitted.continuity.selected_capabilities.contains(wire::CAPABILITY_BED_RECEIPT_V1) {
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
                super::store::purchase_recovery::execute(
                    self, admitted, command_id, kind, payload, None,
                )
                .await,
            ));
        }
        let runtime = self.runtime.lock().await;
        if !actor_is_current(&runtime, admitted) {
            return None;
        }
        if let Some(fence) = admitted.item_fence {
            self.states.server_modals.release_unreachable_beds(&runtime, fence.runtime_scope);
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
            warning::offer(self, admitted, root).await;
        }
        if kind == oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION {
            return store::start(self, admitted, root, payload).await;
        }
        if kind == oteryn_protocol_oteryn::server_modal::COMMAND_TYPE_SERVER_MODAL_ANSWER
            && let Some(reply) = store::answer(self, admitted, root, command_id, payload, original_payload).await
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
        ) {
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
        fn server_modal_login_notice(&self, admitted: connection::AdmittedSession) {
            self.queue_login_notice(admitted);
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
            self.offer_bed_modal(admitted, command_id, target, resolved).await
        }
    };
}
pub(super) use composed_methods;
