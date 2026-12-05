//! The CHASE-1 actor step clock of the in-memory connection test owners, shared by the
//! Channel and House connection tests (#3760 r1).
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::attack::ChannelAttackStates;
use std::cell::RefCell;
use std::sync::Arc;
use tokio::time::Instant;

/// The step clocks a production owner keeps in its `ChannelAttackStates`, claimed and
/// recorded at the current (paused) test clock. It dereferences to the owner state, so a
/// test can also claim the clock for a contending connection.
#[derive(Default)]
pub(super) struct StepPacingFake(RefCell<ChannelAttackStates>);

impl StepPacingFake {
    /// `FreshAdmissionAuthority::begin_actor_step` of the owner.
    pub(super) fn begin_actor_step(
        &self,
        actor: ExactActorRef,
        holder: &Arc<()>,
    ) -> Option<Instant> {
        self.0
            .borrow_mut()
            .begin_step(actor, holder, Instant::now())
    }

    /// `FreshAdmissionAuthority::record_actor_step_deadline` of the owner.
    pub(super) fn record_actor_step_deadline(
        &self,
        actor: ExactActorRef,
        holder: &Arc<()>,
        due: Option<Instant>,
    ) {
        self.0
            .borrow_mut()
            .record_step_deadline(actor, holder, Instant::now(), due);
    }

    /// Holds `actor`'s clock until `due`, as a step of another connection that ended now.
    pub(super) fn hold_until(&self, actor: ExactActorRef, due: Instant) {
        let other = Arc::new(());
        let now = Instant::now();
        let mut states = self.0.borrow_mut();
        if states.begin_step(actor, &other, now).is_none() {
            states.record_step_deadline(actor, &other, now, Some(due));
        }
    }
}

impl std::ops::Deref for StepPacingFake {
    type Target = RefCell<ChannelAttackStates>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
