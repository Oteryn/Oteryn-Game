//! Deterministic cancellation at actual source preparation and durable boundaries.
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use std::cell::RefCell;
use std::sync::Arc;
use tokio::sync::Notify;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Point {
    BeforeNames,
    BeforeWrite,
    AfterWrite,
}

thread_local! {
    pub static PAUSE: RefCell<Option<(CommandRef, Point, Arc<Notify>)>> = const { RefCell::new(None) };
    pub static REFUSE_HANDOFF: RefCell<Option<CommandRef>> = const { RefCell::new(None) };
}

tokio::task_local! {
    pub static ISSUED_SOURCE: (CommandRef, Arc<(Notify, Notify)>);
}

pub async fn wait_with_issued_source_for_test(command: UseCommand) {
    if let Ok(Some(barrier)) = ISSUED_SOURCE.try_with(|(reference, barrier)| {
        (reference.game_session_id() == command.game_session_id
            && reference.command_id().get() == command.command_id)
            .then(|| Arc::clone(barrier))
    }) {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
}

pub fn install(command: CommandRef, point: Point) -> Arc<Notify> {
    let reached = Arc::new(Notify::new());
    PAUSE.set(Some((command, point, Arc::clone(&reached))));
    reached
}

pub async fn at(point: Point, command: UseCommand) {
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

pub fn refuse_handoff(command: CommandRef) -> bool {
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
