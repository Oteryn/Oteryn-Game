//! Deterministic cancellation at actual source preparation and durable boundaries.
use super::{CommandId, CommandRef, UseCommand};
use std::cell::RefCell;
use std::sync::Arc;
use tokio::sync::Notify;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Point {
    BeforeNames,
    BeforeWrite,
    AfterWrite,
}

thread_local! {
    static PAUSE: RefCell<Option<(CommandRef, Point, Arc<Notify>)>> = const { RefCell::new(None) };
    static REFUSE_HANDOFF: RefCell<Option<CommandRef>> = const { RefCell::new(None) };
}

tokio::task_local! {
    static ISSUED_SOURCE: (CommandRef, Arc<(Notify, Notify)>);
}

pub(super) async fn wait_with_issued_source_for_test(command: UseCommand) {
    if let Ok(Some(barrier)) = ISSUED_SOURCE.try_with(|(reference, barrier)| {
        (reference.game_session_id() == command.game_session_id
            && reference.command_id().get() == command.command_id)
            .then(|| Arc::clone(barrier))
    }) {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
}

fn install(command: CommandRef, point: Point) -> Arc<Notify> {
    let reached = Arc::new(Notify::new());
    PAUSE.set(Some((command, point, Arc::clone(&reached))));
    reached
}

pub(super) async fn at(point: Point, command: UseCommand) {
    let Ok(id) = CommandId::new(command.command_id) else {
        return;
    };
    let command = CommandRef::new(command.game_session_id, id);
    let reached = PAUSE.with(|pause| {
        let mut pause = pause.borrow_mut();
        if pause
            .as_ref()
            .is_some_and(|(original, selected, _)| *original == command && *selected == point)
        {
            pause.take().map(|(_, _, reached)| reached)
        } else {
            None
        }
    });
    if let Some(reached) = reached {
        reached.notify_one();
        std::future::pending::<()>().await;
    }
}

pub(super) fn refuse_handoff(command: CommandRef) -> bool {
    REFUSE_HANDOFF.with(|selected| {
        let mut selected = selected.borrow_mut();
        if *selected == Some(command) {
            selected.take();
            true
        } else {
            false
        }
    })
}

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
