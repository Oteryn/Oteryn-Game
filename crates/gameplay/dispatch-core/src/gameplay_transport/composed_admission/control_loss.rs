//! Core part of `gameplay_transport::composed_admission::control_loss`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

impl AdmissionOwners<'_, '_, '_> {
    /// Drop the lost entry of `session` only if it is still the one that ended at
    /// `generation`; a later resumed and lost again connection keeps its own entry.
    /// Keep this conditional removal separate from terminal cleanup: resume uses it too.
    pub fn forget_lost(&self, session: GameSessionId, generation: u64) {
        self.states.remove_lost_if(session, |entry| {
            entry.continuity.connection_generation == generation
        });
    }

    /// Step (c) for a durable outcome that did not end the hold in this attempt (`NotApplicable`,
    /// `NotExpired`): lift the fence with its exact token only if a durable read shows the session
    /// still holding the lease. TERMINAL is absorbing, so a non-terminal read after the attempt
    /// proves the session held it at the attempt too. A terminal row settles as terminal, with the
    /// session kept fenced; an unreadable row keeps the fence. A fence another release of the
    /// epoch still holds is left to it (`FenceHolders`); a resume of the epoch may already have
    /// lifted it.
    pub async fn settle_unended(
        &self,
        store: &FreshAdmissionStore,
        actor: ExactActorRef,
        hold: &mut FenceHold,
    ) -> UnendedSettle {
        let Ok(current) = AdmissionRetryBudget::for_command(self.root)
            .retry_durability("logout_settle", async || {
                store.try_current_session(hold.session).await
            })
            .await
        else {
            return UnendedSettle::Unknown;
        };
        if current.session_state() == GameSessionState::Terminal {
            #[cfg(feature = "qualification-clock")]
            super::super::connection::step_clock_trace::record_logout_release();
            return UnendedSettle::Terminal;
        }
        match self
            .states
            .fence_holders
            .lift(&mut *self.runtime.lock().await, actor, hold)
        {
            Ok(()) => UnendedSettle::Lifted,
            Err(_) => UnendedSettle::Unknown,
        }
    }
}
