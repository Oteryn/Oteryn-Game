//! MOUNTTAME: carried item USE on a current creature or map machine.
mod music_box_cues;
pub(super) mod quest_objects;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::mount_taming::Receipt;

use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
use super::item_view::ItemKey;
use crate::foundation::{CommandRef, ExactActorRef};
#[cfg(feature = "qualification-taming")]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::mount_taming::qualification_draw;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::mount_taming::{
    STALL_MOUNT_TAMING_COMMIT, test_draw, world_item_rule,
};
use oteryn_protocol_oteryn::world_object::UseIntent;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn recover_mount_taming(
        &self,
        command: CommandRef,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        retained: &Receipt,
    ) -> Option<()> {
        self.items()
            .recover_mount_taming(command, fence, retained)
            .await
    }

    pub(in crate::gameplay_transport) fn is_mount_taming_machine(
        &self,
        intent: &UseIntent,
    ) -> bool {
        self.items().is_mount_taming_machine(intent)
    }

    pub(in crate::gameplay_transport) async fn tame_mount_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        item_target: Option<ItemKey>,
        visible: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        self.items()
            .tame_mount_impl(actor, command, intent, source, item_target, visible)
            .await
    }

    pub(super) async fn use_quest_tool_object(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        item_target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_quest_tool_object(actor, command, intent, source, item_target)
            .await
    }
}

#[cfg(feature = "qualification-taming")]
pub use qualification_draw::arm as arm_qualification_taming_draw;
