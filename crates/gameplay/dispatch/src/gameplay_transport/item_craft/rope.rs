//! Carried rope climbs a rope spot or pulls through a resolved open hole.
use super::*;
#[cfg(test)]
use crate::content::{LogicalCell, NativeEntryMovementCells};
#[cfg(test)]
use crate::foundation::ChannelRuntimeV1;
#[cfg(test)]
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_movement::gameplay_transport::rope::RopeUseError;
#[cfg(test)]
use oteryn_gameplay_dispatch_movement::gameplay_transport::rope::{RopeTurn, carried_rope, rope_in_channel};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_movement::gameplay_transport::rope::{ROPE_INSTANCE_PROBE_BUSY, ROPE_PULL_LOST_ACK, ROPE_TOOL_ENTERED};
#[cfg(test)]
use oteryn_simulation_determinism::SemanticTimeMicros;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The climb of a rope spot from the memory of the Channel. The rope is looked for in the
    /// copy of the carried items, and nothing is spent. `None`: nothing has happened, and the
    /// rope owner decides: another target, a hole, or a tool that can jam.
    pub(in crate::gameplay_transport) async fn climb_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        intent: &UseIntent,
        targets: (Option<ItemKey>, Option<ItemKey>),
    ) -> Option<UseOutcome> {
        self.movement()
            .climb_from_memory(actor, command, fence, intent, targets)
            .await
    }

    pub(in crate::gameplay_transport) async fn use_rope_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, RopeUseError> {
        self.movement()
            .use_rope_tool(actor, command, intent, source, target)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "rope_tests.rs"]
mod tests;
