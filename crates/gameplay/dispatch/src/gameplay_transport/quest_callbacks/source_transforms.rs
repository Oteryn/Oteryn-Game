//! Resolve the authored remote object under the same Channel owner as the offering.
use super::*;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::source_transforms::{prepare, prepare_decay, prepare_pair};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_carried_target_transform(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: ([u8; 16], &str),
        target: ([u8; 16], &str),
        intent: Vec<u8>,
        catalogue: &std::sync::Arc<oteryn_gameplay_quests::quest::QuestStateCatalogue>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_carried_target_transform(actor, command, source, target, intent, catalogue)
            .await
    }

    pub(super) async fn select_source_phase(
        &self,
        selected: &mut Vec<&Callback>,
        actor: ExactActorRef,
        command: &UseCommand,
    ) {
        self.quests()
            .select_source_phase(selected, actor, command)
            .await;
    }
}
