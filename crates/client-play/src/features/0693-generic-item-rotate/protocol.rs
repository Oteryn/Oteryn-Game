//! Resolve the clicked item's appearance and send its current session identity.
#![cfg(bevy_shell)]

use crate::{
    combat_input::PlayCommand,
    play::{GroundItem, Outbox, PlayLink, PlayView, mailbox::lock},
};
use oteryn_client_runtime::{raw_feature::FeatureCommand, world_interaction::Target};
use oteryn_session::{item_rotate as wire, world_context::world_object::UseTarget};
use oteryn_renderer::TileCoord;
use oteryn_session::{CommandStatus, EntityDetail, GatedCommandResult};

#[derive(Debug, Default)]
pub(in crate::play) struct State {
    selected: bool,
    pub(in crate::play) pending: bool,
}

impl Outbox {
    pub(in crate::play) fn item_rotate_initialize(&self, selected: bool) {
        lock(&self.0).item_rotate = State {
            selected,
            pending: false,
        };
    }

    pub(in crate::play) fn item_rotate_result(&self, result: &GatedCommandResult) {
        use crate::play::feature_local_text_messages::view::NoticeKind;
        use wire::UseDisposition;
        let mut mailbox = lock(&self.0);
        if !std::mem::take(&mut mailbox.item_rotate.pending) {
            return;
        }
        let message = match (result.status, wire::decode_use_result(&result.payload)) {
            (CommandStatus::DuplicateOutcomeExpired, _) => tr!("Item rotation result expired."),
            (CommandStatus::Accepted | CommandStatus::DuplicateReplay, Ok(UseDisposition::Committed)) => {
                tr!("Item rotated.")
            }
            (_, Ok(UseDisposition::NothingToUse)) => tr!("This item cannot be rotated."),
            (_, Ok(UseDisposition::StaleState)) => tr!("The item changed. Select it again to rotate it."),
            (_, Ok(UseDisposition::TooFar)) => tr!("Move closer."),
            (_, Ok(UseDisposition::Rejected)) => tr!("Item rotation was refused."),
            (_, Ok(UseDisposition::Exhausted)) => tr!("You are exhausted."),
            (_, Ok(UseDisposition::Locked)) => tr!("It is locked."),
            (_, Ok(UseDisposition::NotPossible)) => tr!("Sorry, not possible."),
            (CommandStatus::Rejected, Err(_)) if result.payload.is_empty() => {
                tr!("Item rotation was refused.")
            }
            _ => tr!("Invalid item rotation reply."),
        };
        mailbox.window_notice(NoticeKind::System, message.into());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn bevy_item_rotate_selected(&self) {
        self.item_rotate_initialize(true);
    }
}

impl PlayLink {
    pub fn item_rotate_available(&self) -> bool {
        let mailbox = lock(&self.mailbox);
        mailbox.item_rotate.selected
            && !mailbox.item_rotate.pending
            && !mailbox.world_input_blocked()
    }

    pub fn item_rotate(&self, target: &UseTarget) -> bool {
        let Ok(payload) = wire::encode(target) else {
            return false;
        };
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.item_rotate.selected
            || mailbox.item_rotate.pending
            || mailbox.world_input_blocked()
        {
            return false;
        }
        if self
            .commands
            .send(PlayCommand::Feature(FeatureCommand {
                capability: wire::CAPABILITY_ITEM_ROTATE_V1,
                kind: wire::COMMAND_TYPE_ITEM_ROTATE,
                payload,
            }))
            .is_err()
        {
            return false;
        }
        mailbox.item_rotate.pending = true;
        true
    }
}

impl PlayView {
    pub fn world_rotate_target(&self, tile: TileCoord) -> Option<UseTarget> {
        let appearance = match self.scene().item_target_at(tile)? {
            GroundItem::Map { item, .. } => item.appearance_id,
            GroundItem::Entity { reference, .. } => {
                self.entities
                    .iter()
                    .find_map(|entity| match entity.detail {
                        EntityDetail::ObjectWithAppearance { appearance_id, .. }
                            if entity.entity == reference =>
                        {
                            Some(appearance_id.get())
                        }
                        _ => None,
                    })?
            }
        };
        if !self.scene().item_rotatable(appearance) {
            return None;
        }
        match self.world_context_target_for(tile, true)? {
            Target::Item(handle) => Some(UseTarget::Item(handle)),
            Target::Object(target) => Some(UseTarget::WorldObject(target)),
            _ => None,
        }
    }
}
