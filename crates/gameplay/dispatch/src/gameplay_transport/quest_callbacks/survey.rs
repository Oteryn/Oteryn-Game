//! Normal carried and Ground item USEs enter the fenced world callback writer.
use super::*;
use oteryn_protocol_oteryn::world_object::UseIntent;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_survey_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: [u8; 16],
        carried_item: Option<&str>,
    ) -> Result<Option<UseOutcome>, ()> {
        self.quests()
            .use_survey_tool(actor, command, intent, source, carried_item)
            .await
    }
}
