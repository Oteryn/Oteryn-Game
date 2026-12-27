//! Carried tools on whatever a map object shows now, and the tool that nothing else takes.
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_quests::quest::live_targets::LiveTarget;
use oteryn_protocol_oteryn::world_object::UseIntent;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::live_targets::matches;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::live_targets::place;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::live_targets::show_effect;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_unmatched_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<[u8; 16]>,
        arg5: (u64, Option<&WorldObjectTarget>),
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_unmatched_tool(actor, command, intent, source, arg5)
            .await
    }
}

#[cfg(test)]
#[path = "live_targets_tests.rs"]
mod tests;
