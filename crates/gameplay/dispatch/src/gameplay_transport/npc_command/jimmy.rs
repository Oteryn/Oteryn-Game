use super::*;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_npccmd::jimmy::remaining;

pub(in crate::gameplay_transport) fn greet(
    admission: &super::super::ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    remaining: usize,
) -> Result<&'static str, NpcIntentDisposition> {
    oteryn_gameplay_dispatch_npccmd::jimmy::greet(
        &admission.states.npc_conversations.jimmy_assassins,
        admission.quest_catalogue.as_deref(),
        &admission.movement_cells,
        runtime,
        remaining,
    )
}

#[cfg(test)]
impl NpcConversations {
    pub(in crate::gameplay_transport) fn jimmy_roster_for_fixture(
        &self,
    ) -> Result<Vec<ExactActorRef>, &'static str> {
        self.jimmy_assassins
            .lock()
            .map(|actors| actors.clone())
            .map_err(|_| "Jimmy roster")
    }
}
