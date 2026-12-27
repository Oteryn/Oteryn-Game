//! What players and fights still owe when the Channel stops: used weapon charges, taken fight
//! items, the cooldowns of dead bosses, paid door entries and what quest scripts owe. Such a debt
//! lives in memory only while somebody will settle it, so the planned stop settles all of them.
use super::ComposedFreshAdmission;
use super::last_position::LastPositionFlush;
use super::operator_event;
use crate::foundation::GameSessionId;
use oteryn_foundation::CancellationToken;
use std::time::Duration;
use tokio::time::Instant;

/// How long a planned stop waits for the debts, before the list and the last positions, which
/// have their own time. In the usual case nobody owes anything.
pub const DEBTS_AT_STOP: Duration = Duration::from_secs(3);
const RETRY_PAUSE: Duration = Duration::from_millis(100);

#[cfg(test)]
tokio::task_local! {
    /// Counts the calls of [`ComposedFreshAdmission::settle_debts_at_stop`].
    pub(super) static SETTLED_AT_STOP: std::sync::Arc<std::sync::atomic::AtomicUsize>;
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Settle once what this Channel or Instance owes. The number that is still open.
    pub(super) async fn settle_debts(&self) -> usize {
        let charges = Box::pin(self.settle_all_charges()).await;
        // One pass takes a few uses only, so go on while it ends some.
        let mut uses = usize::MAX;
        loop {
            let open = {
                let states = self.states.spell_states.lock().await;
                states.encounter_phases.paid_uses.len()
            };
            if open == 0 || open >= uses {
                break;
            }
            uses = open;
            Box::pin(self.settle_lost_uses()).await;
        }
        let (debtors, callers) = {
            let states = self.states.spell_states.lock().await;
            let phases = &states.encounter_phases;
            (phases.kill_debtors(usize::MAX), phases.door_callers())
        };
        for session in debtors {
            Box::pin(self.settle_kill_charges(session)).await;
        }
        // Nobody goes in any more, so an entry that may be paid gives its cooldown back.
        for session in callers {
            Box::pin(self.end_door_calls(session)).await;
        }
        for session in self.script_debtors() {
            Box::pin(self.settle_script_debts(session, true)).await;
        }
        charges.saturating_add(self.open_debts().await)
    }

    /// Settle what this session owes while its fence still holds: taken fight items, cooldowns of
    /// dead bosses and what quest scripts owe. Every end of a session and every move of its
    /// player to another owner asks this. An error names what is still open, and the caller comes
    /// again. `last`: see [`ComposedFreshAdmission::settle_script_debts`].
    pub(super) async fn settle_session_debts(
        &self,
        session: GameSessionId,
        last: bool,
    ) -> Result<(), &'static str> {
        if !Box::pin(self.settle_lost_uses_of(session)).await {
            return Err("fight_items");
        }
        if !Box::pin(self.settle_kill_charges(session)).await {
            return Err("boss_cooldowns");
        }
        if !Box::pin(self.settle_script_debts(session, last)).await {
            return Err("quest_script_debts");
        }
        Ok(())
    }

    /// The same for players who move between a Channel and an Instance. The move may still be
    /// refused, so no debt ends unpaid here.
    pub(super) async fn settle_moving_sessions(
        &self,
        sessions: &[GameSessionId],
    ) -> Result<(), &'static str> {
        for session in sessions {
            if !Box::pin(self.end_door_calls(*session)).await {
                return Err("boss_door_calls");
            }
            self.settle_session_debts(*session, false).await?;
        }
        Ok(())
    }

    async fn open_debts(&self) -> usize {
        let states = self.states.spell_states.lock().await;
        states.encounter_phases.open_debts() + self.open_script_debts()
    }

    /// Settle every debt of the Channel and of its Instances before a planned stop. It runs
    /// after the last input, while the sessions still belong to this owner and before the list
    /// ends, because a charge may go into the list. From here on nobody hits, so no new debt
    /// comes. The number that is still open after a bounded time.
    pub(super) async fn settle_debts_at_stop(&self) -> usize {
        #[cfg(test)]
        let _ = SETTLED_AT_STOP
            .try_with(|calls| calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        self.states.input_gate.stand_still();
        let until = Instant::now() + DEBTS_AT_STOP;
        let open = loop {
            let pass = tokio::time::timeout_at(until, Box::pin(self.settle_every_owner())).await;
            let open = match pass {
                Ok(open) => open,
                // The pass was cut off, so something of it is open.
                Err(_) => self.open_debts().await.max(1),
            };
            if open == 0 || Instant::now() + RETRY_PAUSE >= until {
                break open;
            }
            tokio::time::sleep(RETRY_PAUSE).await;
        };
        if open > 0 {
            operator_event(&format!("event=channel_debts_unsettled open={open}"));
        }
        open
    }

    async fn settle_every_owner(&self) -> usize {
        // Nobody changes between the Channel and an Instance meanwhile.
        let _transition = self.activity_runtimes.transitions.lock().await;
        let mut open = self.settle_owner_at_stop().await;
        match self.activity_runtimes.activity_owners() {
            Ok(owners) => {
                for owner in owners {
                    let view = self.runtime_view(&owner);
                    open = open.saturating_add(view.settle_owner_at_stop().await);
                }
            }
            Err(()) => open = open.saturating_add(1),
        }
        open
    }

    async fn settle_owner_at_stop(&self) -> usize {
        // A swing that began before the stop ends first; its charge and its kill count too.
        // Without the lane one may still run, so the owner looks again.
        let swinging = usize::from(self.optional_spell_lane_permit().await.is_none());
        self.settle_debts().await;
        // Rewards that waited for a cooldown. A death in this queue may bring a new debt.
        let rewards = Box::pin(self.drain_held_rewards()).await;
        let debts = self.settle_debts().await;
        swinging.saturating_add(rewards).saturating_add(debts)
    }

    /// The node's planned stop: the debts, then the end of the list, then the positions. The
    /// node withdraws the right to the sessions only after this.
    pub(super) async fn flush_at_stop(
        &self,
        flush: &LastPositionFlush,
        list_stop: &CancellationToken,
        list_saved: &CancellationToken,
    ) {
        flush.requested().await;
        self.states.input_gate.quiesce().await;
        self.settle_debts_at_stop().await;
        // Unsaved items go next: no command adds one any more, and the sessions are still
        // fenced in.
        list_stop.cancel();
        list_saved.cancelled().await;
        flush.serve(self).await;
    }
}
