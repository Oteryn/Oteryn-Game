//! Core part of `gameplay_transport::character_progression_binding::seam`, moved unchanged from `oteryn-gameplay-dispatch`.

use std::cell::RefCell;
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitializerFault {
    /// The round fails before the initializer runs.
    FailBeforeCommit,
    /// The initializer runs and commits; its acknowledgement is replaced by a retryable
    /// error.
    LoseAcknowledgement,
}

#[derive(Default)]
pub struct Script {
    pub faults: VecDeque<Option<InitializerFault>>,
    pub calls: u32,
}

tokio::task_local! {
    pub static SCRIPT: RefCell<Script>;
}

pub(super) fn enter() -> Option<InitializerFault> {
    SCRIPT
        .try_with(|script| {
            let mut script = script.borrow_mut();
            script.calls += 1;
            script.faults.pop_front().flatten()
        })
        .ok()
        .flatten()
}
