//! Server modal values that outlive their connection.
pub mod motd;
pub mod owner;
pub mod rules;
pub mod store;
pub mod warning;
use super::connection::AdmittedSession;
use super::connection::UseOutcome;
use super::item_view::ItemKey;
use super::world_map;
use crate::gameplay_transport::AdmissionOwners;
use crate::map::view;
use crate::map::view::MapEntryKey;
use oteryn_protocol_oteryn::server_modal::CAPABILITY_SERVER_MODAL_V1;
use oteryn_protocol_oteryn::server_modal::Dialog;
use oteryn_protocol_oteryn::world_object::UseDisposition;
pub use owner::ModalHub;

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

/// An uncertain rule commit must not become a refusal or a successful answer.
pub enum ServerModalOutcome {
    Reply(Vec<u8>),
    LoggedOut(Vec<u8>),
    Unavailable,
    Receipt(super::ReceiptOutcome<(oteryn_protocol_oteryn::CommandStatus, Vec<u8>)>),
}

impl AdmissionOwners<'_, '_, '_> {
    pub fn queue_login_notice(&self, admitted: AdmittedSession) {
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

    pub fn server_modal_dialog_pending(&self, admitted: AdmittedSession, dialog_id: u32) -> bool {
        self.states
            .server_messages
            .connection_root(
                admitted.game_session_id,
                admitted.continuity.connection_generation,
            )
            .is_some_and(|root| self.states.server_modals.pending_dialog(root, dialog_id))
    }
}

pub fn actor_is_current(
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

impl AdmissionOwners<'_, '_, '_> {
    pub async fn read_training_book(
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
        let at = super::bundle_map_position::bundle_map_position(
            &mut runtime,
            self.movement_cells(),
            actor,
        )?;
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
}
