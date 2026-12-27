//! MOUNTTAME: carried item USE on a current creature or map machine.
mod music_box_cues;
pub(super) mod quest_objects;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::mount_taming::Receipt;

use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
use super::item_view::ItemKey;
use crate::foundation::{CommandRef, ExactActorRef};
use oteryn_gameplay_dispatch_items::gameplay_transport::mount_taming::outcome;
#[cfg(feature = "qualification-taming")]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::mount_taming::qualification_draw;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::mount_taming::{
    STALL_MOUNT_TAMING_COMMIT, test_draw, world_item_rule,
};
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseDisposition, UseIntent};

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
        if intent.use_with_position.is_some() {
            return self
                .use_quest_tool_object(actor, command, &intent, source, item_target)
                .await;
        }
        let world_object = matches!(intent.use_with_map_item, Some(MapUseTarget::Object(_)));
        let world_machine = self.is_mount_taming_machine(&intent);
        // Machine receipts have their own durable owner. Reconcile them before
        // quest work or fresh input admission, including after tool consumption.
        if !world_machine {
            if world_object
                && let Some(result) = self
                    .use_carried_quest_item(actor, command, &intent, source, None, None, false)
                    .await?
            {
                return Ok(Some(result));
            }
            if let Some(result) = self
                .use_quest_tool_object(actor, command, &intent, source, item_target)
                .await?
            {
                return Ok(Some(result));
            }
        }
        match self
            .tame(
                actor,
                command,
                intent,
                (source, item_target),
                visible,
                world_machine,
            )
            .await
        {
            Ok(value) => {
                if world_machine && value.is_none() {
                    self.mark_use_receipt(command, None);
                }
                Ok(value.map(outcome))
            }
            Err(Some(disposition)) => Ok(Some(outcome(disposition))),
            Err(None) => Err(()),
        }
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

    async fn tame(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        items: (Option<ItemKey>, Option<ItemKey>),
        visible: bool,
        world_machine: bool,
    ) -> Result<Option<UseDisposition>, Option<UseDisposition>> {
        self.items()
            .tame(actor, command, intent, items, visible, world_machine)
            .await
    }
}

#[cfg(feature = "qualification-taming")]
pub use qualification_draw::arm as arm_qualification_taming_draw;
