//! What the quest scripts owe their players: due credits and the changes of worn items.
//!
//! The ledger and the payments live in the core and in the quests package; the end of a session
//! asks here for its settlement.
use super::*;
use std::collections::BTreeSet;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_debts::Payment;
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_debts::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The Channel's own pass over the due debts.
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn pay_due_script_debts(&self) {
        self.quests().pay_due_script_debts().await;
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) fn owe_credit_for_test(
        &self,
        arg1: (ExactActorRef, GameSessionId),
        command: CommandRef,
        row: &str,
    ) {
        self.quests().owe_credit_for_test(arg1, command, row);
    }

    pub(in crate::gameplay_transport) async fn settle_script_debts(
        &self,
        session: GameSessionId,
        last: bool,
    ) -> bool {
        self.quests().settle_script_debts(session, last).await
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
