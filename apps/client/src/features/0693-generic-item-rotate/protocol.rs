//! The generic rotation command names the visible placement or live item handle.
use crate::play::{Outbox, mailbox::lock};
#[cfg(bevy_shell)]
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_protocol_oteryn::item_rotate as wire;
#[cfg(bevy_shell)]
use oteryn_protocol_oteryn::world_object::UseTarget;
use oteryn_session::{CommandStatus, GatedCommandResult};

pub(crate) const CAPABILITY: u32 = wire::CAPABILITY_ITEM_ROTATE_V1;

#[cfg(bevy_shell)]
use crate::{
    combat_input::PlayCommand,
    play::{GroundItem, PlayLink, PlayView},
};
#[cfg(bevy_shell)]
use oteryn_client_ui::world_interaction::menu::{Menu, Target};

#[cfg(bevy_shell)]
impl PlayLink {
    pub(crate) fn item_rotate_selected(&self) -> bool {
        lock(&self.mailbox).item_rotate_selected
    }

    pub(crate) fn item_rotate(&self, target: &Target) -> bool {
        let mailbox = lock(&self.mailbox);
        if !mailbox.item_rotate_selected || mailbox.world_input_blocked() {
            return false;
        }
        let target = match target {
            Target::Item(handle) => UseTarget::Item(*handle),
            Target::Object(target) => UseTarget::WorldObject(target.clone()),
            _ => return false,
        };
        let Ok(payload) = wire::encode(&target) else {
            return false;
        };
        self.commands
            .send(PlayCommand::Feature(FeatureCommand {
                capability: CAPABILITY,
                kind: wire::COMMAND_TYPE_ITEM_ROTATE,
                payload,
            }))
            .is_ok()
    }
}

#[cfg(bevy_shell)]
impl PlayView {
    pub(crate) fn can_rotate_world_item(&self, link: &PlayLink, menu: &Menu) -> bool {
        let Some(tile) = menu.tile else {
            return false;
        };
        if !matches!(menu.target, Target::Item(_) | Target::Object(_))
            || self.world_context(tile, link).is_none_or(|current| {
                current.target != menu.target || current.binding != menu.binding
            })
        {
            return false;
        }
        let appearance = match self.scene.item_target_at(tile) {
            Some(GroundItem::Map { item, .. }) => Some(item.appearance_id),
            Some(GroundItem::Entity { reference, .. }) => self.entities.iter().find_map(|entity| {
                if entity.entity == reference
                    && let oteryn_session::EntityDetail::ObjectWithAppearance {
                        appearance_id, ..
                    } = entity.detail
                {
                    Some(appearance_id.get())
                } else {
                    None
                }
            }),
            None => None,
        };
        appearance.is_some_and(|id| self.scene.item_rotatable(id))
    }
}

impl Outbox {
    pub(in crate::play) fn item_rotate_result(&self, result: &GatedCommandResult) {
        use wire::UseDisposition;
        let message = match (result.status, wire::decode_use_result(&result.payload)) {
            (CommandStatus::Accepted, Ok(UseDisposition::Committed)) => "Item rotated.",
            (CommandStatus::Accepted, Ok(UseDisposition::TooFar)) => "Too far away.",
            (CommandStatus::Accepted, Ok(UseDisposition::StaleState)) => "The item has changed.",
            _ => "The item cannot be rotated.",
        };
        lock(&self.0)
            .world_context
            .set_feedback(message.into(), std::time::Instant::now());
    }
}
