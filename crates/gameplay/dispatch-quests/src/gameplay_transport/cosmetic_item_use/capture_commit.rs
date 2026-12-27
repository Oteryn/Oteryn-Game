//! A live capture keeps the runtime unavailable until its quest commit is known.

use crate::durability::quest_state::QuestTransitionOutcome;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use oteryn_gameplay_quests::quest::reward_callbacks::DrivenOut;
use std::cell::Cell;

/// What a row says about the creature that its receipt removes.
#[derive(Clone, Copy)]
pub struct Capture<'a> {
    pub key: &'a str,
    pub driven_out: Option<&'a DrivenOut>,
}

pub struct CaptureCommitGuard<'a> {
    pub runtime: &'a mut ChannelRuntimeV1,
    pub capture: bool,
    pub uncertain: Cell<bool>,
}

impl<'a> CaptureCommitGuard<'a> {
    pub fn new(runtime: &'a mut ChannelRuntimeV1, capture: bool) -> Self {
        Self {
            runtime,
            capture,
            uncertain: Cell::new(false),
        }
    }

    pub fn arm(&self) {
        self.uncertain.set(self.capture);
    }

    #[allow(clippy::result_unit_err)]
    pub fn finish(
        &mut self,
        outcome: &QuestTransitionOutcome,
        target: Option<ExactActorRef>,
        capture: Option<Capture<'_>>,
    ) -> Result<(), ()> {
        // A historical receipt grants no fresh authority over this runtime's
        // target, which may be a different creature or incarnation.
        if self.capture && matches!(outcome, QuestTransitionOutcome::Committed(_)) {
            let (Some(target), Some(capture)) = (target, capture) else {
                return Err(());
            };
            // The same terms admitted the target before the commit.
            let summoned = capture.driven_out.is_some_and(|out| out.summoned);
            self.runtime
                .remove_quest_capture_subject(target, capture.key, summoned)
                .map_err(|_| ())?;
        }
        self.uncertain.set(false);
        Ok(())
    }
}

impl Drop for CaptureCommitGuard<'_> {
    fn drop(&mut self) {
        if self.uncertain.get() {
            self.runtime.retire_owner_cycle();
        }
    }
}
