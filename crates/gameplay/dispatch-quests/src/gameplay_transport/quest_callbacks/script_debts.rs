//! The payments of what the quest scripts owe their players. The ledger is in the core.

use crate::durability::quest_state::SourceStepOccurrence;
use crate::foundation::GameSessionId;
#[cfg(any(test, feature = "test-support"))]
use crate::foundation::{CommandRef, ExactActorRef};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_debts::{
    Debt, DebtKey, Lease, Owed, Payment, ScriptDebts,
};
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use std::collections::BTreeSet;
use std::time::Duration;

/// How many debts one pass of the Channel pays; the others wait for the next one.
const PAYMENTS_PER_PASS: usize = 32;
/// A payment may start a script that owes more. One settlement follows at most this many debts.
const DEBTS_PER_SETTLEMENT: usize = 256;

/// What an end has to know of one debt.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AtEnd {
    Settled,
    Open,
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn with_script_debts<T>(&self, change: impl FnOnce(&mut ScriptDebts) -> T) -> Option<T> {
        let mut scripts = self.states.quest_callbacks.scripts.lock().ok()?;
        Some(change(&mut scripts.debts))
    }

    /// The Channel's own pass, bounded by [`PAYMENTS_PER_PASS`].
    pub async fn pay_due_script_debts(&self) {
        let now = self.owner_now().get();
        let due = self
            .with_script_debts(|debts| debts.due(now, PAYMENTS_PER_PASS))
            .unwrap_or_default();
        for key in due {
            self.pay_script_debt(key).await;
        }
    }

    /// One try. `None`: another payer has it.
    async fn pay_script_debt(&self, key: DebtKey) -> Option<Payment> {
        let now = self.owner_now().get();
        let lease = self.with_script_debts(|debts| debts.lease(key, now))?;
        let (owed, tried, item, _payer) = match lease {
            Lease::Gone => return Some(Payment::Paid),
            Lease::Busy => return None,
            Lease::Yours {
                owed,
                tried,
                item,
                payer,
            } => (owed, tried, item, payer),
        };
        let player = (owed.actor, owed.session);
        // The writes of items are repeated until nothing is left to do.
        let of_items = |done| if done { Payment::Paid } else { Payment::Later };
        let payment = match &owed.debt {
            Debt::Credit { callback, wearing } => {
                Box::pin(self.pay_script_credit(key, &owed, (callback.as_str(), *wearing), tried))
                    .await
            }
            Debt::Exchange(from, to) => of_items(
                Box::pin(self.exchange_worn(player, owed.command, (*from, *to), None)).await,
            ),
            Debt::RestoreHomecoming(source) => {
                use crate::durability::worn_item_exchange::{HOMECOMING_READY, HOMECOMING_SPENT};
                of_items(
                    Box::pin(self.exchange_worn(
                        player,
                        owed.command,
                        (HOMECOMING_SPENT, HOMECOMING_READY),
                        Some(*source),
                    ))
                    .await,
                )
            }
            Debt::Drop(items) => {
                of_items(Box::pin(self.drop_worn(player, owed.command, items, (key, item))).await)
            }
        };
        // Nothing waits between the last script of a payment and this.
        self.with_script_debts(|debts| match payment {
            Payment::Paid => debts.close(key),
            Payment::Refused | Payment::Later => debts.put_off(key, payment, now),
        });
        Some(payment)
    }

    /// See [`ScriptDebts::name_item`]. `false`: it cannot be remembered, so nothing may be written.
    pub fn name_debt_item(&self, key: DebtKey, item: Option<[u8; 16]>) -> bool {
        self.with_script_debts(|debts| debts.name_item(key, item))
            .is_some()
    }

    /// The player's own fenced transaction. A repeat for the same trigger writes nothing.
    async fn pay_script_credit(
        &self,
        key: DebtKey,
        owed: &Owed,
        (row, wearing): (&str, &[String]),
        tried: bool,
    ) -> Payment {
        let Some(callback) = self
            .host
            .callback_content()
            .iter()
            .find(|callback| callback.key == row)
        else {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                "event=quest_script_credit_lost reason=row",
            );
            return Payment::Paid;
        };
        // What a lost answer wrote may be the very reason why the row says no now.
        if !tried {
            if self.copy_refuses(callback, owed.session).await {
                return Payment::Paid;
            }
            if !wearing.is_empty() {
                let Some(worn) = self.host.worn_equipment(owed.actor, owed.session).await else {
                    return Payment::Later;
                };
                let wears = worn
                    .items
                    .iter()
                    .any(|item| wearing.contains(&item.definition.production_key));
                if !wears {
                    return Payment::Paid;
                }
            }
        }
        // The fence and the write have their own turns, as for the cooldown of a dead boss.
        let read = self
            .root
            .with_own_background_operation(self.current_quest_fence_durable(owed.session))
            .await;
        let fence = match read {
            Ok(Some(fence)) => fence,
            Ok(None) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                    "event=quest_script_debt_lost reason=session",
                );
                return Payment::Paid;
            }
            Err(_) => return Payment::Later,
        };
        let Some(slot) = self.revision_sequencer.try_acquire(fence.character_id) else {
            return Payment::Later;
        };
        if self.with_script_debts(|debts| debts.start(key)).is_none() {
            return Payment::Later;
        }
        let occurrence = SourceStepOccurrence::nearby_use(owed.command, row);
        let payment = self
            .root
            .with_own_background_operation(self.pay_credit(callback, fence, slot, occurrence))
            .await;
        if payment != Payment::Paid {
            return payment;
        }
        let scripts = oteryn_gameplay_quests::quest::quest_scripts::after_credit(row);
        let waits_for_credit = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .is_ok_and(|registry| {
                registry
                    .running
                    .iter()
                    .any(|running| running.turn.command() == Some(owed.command))
            });
        // The next talk or step of the player asks the copy, so it learns the credit now. Without
        // a script that waits for it, a failed read stays with the retry that the credit armed.
        let current = self
            .refresh_quest_session_with(owed.session, false, false)
            .await;
        if let Some(map) = self
            .bundle_map()
            .filter(|_| waits_for_credit || !scripts.is_empty())
        {
            if !current {
                return Payment::Later;
            }
            if !scripts.is_empty() {
                self.run_own_scripts_with_copy(
                    map,
                    (owed.actor, owed.session),
                    owed.command,
                    scripts,
                )
                .await;
            }
        }
        if let Some(message) = &callback.success_message {
            self.states.chat.push_quest_feedback(owed.session, message);
        }
        Payment::Paid
    }

    /// Whether the player's copy shows that the row does not take this player. Without a current
    /// copy the store decides.
    async fn copy_refuses(&self, callback: &Callback, session: GameSessionId) -> bool {
        let copy = || {
            let sessions = self.states.quest_sessions.lock().ok()?;
            let state = sessions.get(&session)?;
            state.copy.as_ref().map(|_| state.retry_at.is_some())
        };
        let refuses = || copy().is_some() && !self.meets_storage(callback, session);
        if !refuses() {
            return false;
        }
        if copy() == Some(true) {
            // An earlier credit may be missing in it.
            self.refresh_quest_session(session, false).await;
        }
        copy() == Some(false) && refuses()
    }

    pub async fn settle_script_debts_once(&self, session: GameSessionId, last: bool) -> AtEnd {
        let mut asked = BTreeSet::new();
        let mut end = AtEnd::Settled;
        loop {
            let next = self.with_script_debts(|debts| {
                debts
                    .of(session)
                    .map(|(key, _)| *key)
                    .find(|key| !asked.contains(key))
            });
            let key = match next {
                Some(Some(key)) if asked.len() < DEBTS_PER_SETTLEMENT => key,
                Some(None) => return end,
                _ => return AtEnd::Open,
            };
            asked.insert(key);
            let lost = match self.pay_script_debt(key).await {
                Some(Payment::Paid) => continue,
                Some(Payment::Refused) => "refused",
                Some(Payment::Later) => {
                    if self
                        .with_script_debts(|debts| debts.holds_end(key))
                        .unwrap_or(true)
                    {
                        end = AtEnd::Open;
                        continue;
                    }
                    "items"
                }
                None => {
                    end = AtEnd::Open;
                    continue;
                }
            };
            if last {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                    "event=quest_script_debt_lost reason={lost}"
                ));
                self.with_script_debts(|debts| debts.close(key));
            }
        }
    }

    pub fn script_debtors(&self) -> BTreeSet<GameSessionId> {
        self.with_script_debts(|debts| debts.debtors())
            .unwrap_or_default()
    }

    /// An unreadable ledger counts as one open debt.
    pub fn open_script_debts(&self) -> usize {
        self.with_script_debts(|debts| debts.len()).unwrap_or(1)
    }
}

/// An end asks this often before its caller has to come again.
pub const PASSES_AT_END: usize = 3;

pub const PAUSE_AT_END: Duration = Duration::from_millis(100);

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// As a script that credits this player.
    #[cfg(any(test, feature = "test-support"))]
    pub fn owe_credit_for_test(
        &self,
        (actor, session): (ExactActorRef, GameSessionId),
        command: CommandRef,
        row: &str,
    ) {
        let debt = Debt::Credit {
            callback: row.to_owned(),
            wearing: &[],
        };
        self.with_script_debts(|debts| {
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
    pub async fn settle_script_debts(&self, session: GameSessionId, last: bool) -> bool {
        for pass in 0..PASSES_AT_END {
            if pass > 0 {
                tokio::time::sleep(PAUSE_AT_END).await;
            }
            let Some(owes) = self.with_script_debts(|debts| debts.of(session).next().is_some())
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
            if self.settle_script_debts_once(session, last).await == AtEnd::Settled {
                return true;
            }
        }
        false
    }
}
