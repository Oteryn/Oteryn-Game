//! What the quest scripts owe their players: due credits and the changes of worn items.
//!
//! The ledger and the payments live in the core and in the quests package; the end of a session
//! asks here for its settlement.
use super::*;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::script_debts::AtEnd;
use std::collections::BTreeSet;
use std::time::Duration;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_debts::Payment;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_debts::*;

/// An end asks this often before its caller has to come again.
const PASSES_AT_END: usize = 3;
const PAUSE_AT_END: Duration = Duration::from_millis(100);

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The Channel's own pass over the due debts.
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn pay_due_script_debts(&self) {
        self.quests().pay_due_script_debts().await;
    }

    /// As a script that credits this player.
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn owe_credit_for_test(
        &self,
        (actor, session): (ExactActorRef, GameSessionId),
        command: CommandRef,
        row: &str,
    ) {
        let debt = Debt::Credit {
            callback: row.to_owned(),
            wearing: &[],
        };
        self.quests().with_script_debts(|debts| {
            debts.owe(Owed {
                debt,
                actor,
                session,
                command,
                due_us: 0,
            });
        });
    }

    /// Settle what the scripts owe this session, before it ends or loses its control. `false`
    /// keeps the end waiting. `last`: nobody comes back to these debts, so one that the rules
    /// refuse ends here; before that it only waits no longer.
    pub(in crate::gameplay_transport) async fn settle_script_debts(
        &self,
        session: GameSessionId,
        last: bool,
    ) -> bool {
        for pass in 0..PASSES_AT_END {
            if pass > 0 {
                tokio::time::sleep(PAUSE_AT_END).await;
            }
            let Some(owes) = self
                .quests()
                .with_script_debts(|debts| debts.of(session).next().is_some())
            else {
                return false;
            };
            if !owes {
                return true;
            }
            match self.debt_owner(session).await {
                Ok(Some(_)) => {}
                Ok(None) => {
                    self.close_script_debts(session);
                    return true;
                }
                Err(_) => return false,
            }
            if self.quests().settle_script_debts_once(session, last).await == AtEnd::Settled {
                return true;
            }
        }
        false
    }

    pub(in crate::gameplay_transport) fn script_debtors(&self) -> BTreeSet<GameSessionId> {
        self.quests().script_debtors()
    }

    pub(in crate::gameplay_transport) fn open_script_debts(&self) -> usize {
        self.quests().open_script_debts()
    }
}

#[cfg(test)]
#[path = "script_debts_tests.rs"]
mod tests;
