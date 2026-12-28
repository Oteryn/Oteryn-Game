//! Deterministic cancellation at actual source preparation and durable boundaries.
use super::CommandRef;
use oteryn_gameplay_dispatch_quests::gameplay_transport::item_use::soul_war_source::test_pause::{
    ISSUED_SOURCE, Point, REFUSE_HANDOFF, install,
};
use std::sync::Arc;
use tokio::sync::Notify;

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn hold_source_use_gate_for_test(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
    ) -> Result<(), oteryn_protocol_oteryn::world_object::UseDisposition> {
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        super::rotten_essence::gate(&mut states, &runtime, actor, session).start_drink(u64::MAX)
    }

    pub(in crate::gameplay_transport) async fn with_issued_soul_war_source_for_test<
        F: std::future::Future,
    >(
        &self,
        reference: CommandRef,
        barrier: Arc<(Notify, Notify)>,
        future: F,
    ) -> F::Output {
        ISSUED_SOURCE.scope((reference, barrier), future).await
    }

    pub(in crate::gameplay_transport) fn pause_soul_war_before_names_for_test(
        &self,
        command: CommandRef,
    ) -> Arc<Notify> {
        install(command, Point::BeforeNames)
    }

    pub(in crate::gameplay_transport) fn pause_soul_war_before_write_for_test(
        &self,
        command: CommandRef,
    ) -> Arc<Notify> {
        install(command, Point::BeforeWrite)
    }

    pub(in crate::gameplay_transport) fn pause_soul_war_after_write_for_test(
        &self,
        command: CommandRef,
    ) -> Arc<Notify> {
        install(command, Point::AfterWrite)
    }

    pub(in crate::gameplay_transport) fn refuse_soul_war_handoff_once_for_test(
        &self,
        command: CommandRef,
    ) {
        REFUSE_HANDOFF.set(Some(command));
    }
}
