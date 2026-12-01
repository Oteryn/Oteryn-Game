use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn hireling_actor_bindings(
        runtime: &ChannelRuntimeV1,
        observer: ExactActorRef,
        session: GameSessionId,
    ) -> Option<oteryn_protocol_oteryn::hireling::management::Reply> {
        house_hireling_view::hireling_actor_bindings(runtime, observer, session)
    }
}

#[cfg(test)]
#[path = "house_hireling_view/tests.rs"]
mod tests;
