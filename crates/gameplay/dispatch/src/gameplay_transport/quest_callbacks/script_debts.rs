//! What the quest scripts owe their players: due credits and the changes of worn items.
//!
//! A debt lives in Channel memory only while somebody will settle it. The Channel tries it again
//! as long as the session lives, first every second and later more slowly. The end of the
//! session and the planned stop settle it before the session gives its character up. Every try
//! has the same durable command, so a payment whose answer was lost is found again.
use super::*;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::quest_state::SourceStepOccurrence;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Weak};
use std::time::Duration;

const SECOND_US: u64 = 1_000_000;
/// This many tries come every second.
const QUICK_TRIES: u32 = 30;
/// The pause of a debt that is still open after them.
const SLOW_US: u64 = 30 * SECOND_US;
/// How many debts one pass of the Channel pays; the others wait for the next one.
const PAYMENTS_PER_PASS: usize = 32;
/// An end asks this often before its caller has to come again.
const PASSES_AT_END: usize = 3;
const PAUSE_AT_END: Duration = Duration::from_millis(100);
/// A payment may start a script that owes more. One settlement follows at most this many debts.
const DEBTS_PER_SETTLEMENT: usize = 256;
/// After this many tries at an end, a change of a worn item holds the player no longer. He still
/// has the item, so nothing that was his is lost.
const ITEM_TRIES_AT_END: u8 = 10;

/// What a script owes a player.
#[derive(Clone, Debug)]
pub(super) enum Debt {
    Credit {
        callback: String,
        /// The player has to wear one of these, or nothing is asked.
        wearing: &'static [String],
    },
    /// The first of these worn items becomes the second.
    Exchange(&'static str, &'static str),
    /// One of these worn items falls to the ground.
    Drop(&'static [String]),
}

#[derive(Clone)]
pub(super) struct Owed {
    pub(super) debt: Debt,
    pub(super) actor: ExactActorRef,
    pub(super) session: GameSessionId,
    pub(super) command: CommandRef,
    pub(super) due_us: u64,
}

impl Owed {
    /// Both have one durable receipt.
    fn is_same(&self, other: &Self) -> bool {
        self.session == other.session
            && self.command == other.command
            && match (&self.debt, &other.debt) {
                (Debt::Credit { callback: one, .. }, Debt::Credit { callback: two, .. }) => {
                    one == two
                }
                (Debt::Exchange(from, to), Debt::Exchange(old, new)) => (from, to) == (old, new),
                (Debt::Drop(one), Debt::Drop(two)) => one == two,
                _ => false,
            }
    }
}

/// The answer to one try.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Payment {
    /// Nothing is left to do.
    Paid,
    /// The rules of the row said no, and nothing is written. It may be paid later.
    Refused,
    /// Somebody was busy, or the answer was lost.
    Later,
}

impl Payment {
    pub(super) fn of_transition(
        outcome: &Result<QuestTransitionOutcome, CharacterProgressionError>,
    ) -> Self {
        use crate::durability::DurabilityError::{CommitRejected, InvalidStoredState};
        match outcome {
            Ok(
                QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_),
            ) => Self::Paid,
            Err(
                CharacterProgressionError::CharacterRevisionMismatch
                | CharacterProgressionError::TaskBoardReadFailed(_),
            ) => Self::Later,
            Err(CharacterProgressionError::Unavailable(error))
                if !matches!(error, CommitRejected | InvalidStoredState) =>
            {
                Self::Later
            }
            Ok(_) | Err(_) => Self::Refused,
        }
    }
}

pub(super) type DebtKey = (GameSessionId, u64);

struct Open {
    owed: Owed,
    /// A payment has started, so its answer may be lost.
    tried: bool,
    /// The worn item that an earlier try named. The answer to that try may be lost, so its
    /// receipt is read before another item is looked for.
    item: Option<[u8; 16]>,
    failed: u32,
    failed_at_end: u8,
    /// Alive while somebody pays.
    payer: Weak<()>,
}

/// The right to pay one debt.
enum Lease {
    /// The debt is paid.
    Gone,
    /// Somebody else pays it now.
    Busy,
    Yours {
        owed: Owed,
        tried: bool,
        item: Option<[u8; 16]>,
        payer: Arc<()>,
    },
}

/// The open debts, by session.
#[derive(Default)]
pub(super) struct ScriptDebts {
    open: BTreeMap<DebtKey, Open>,
    next: u64,
}

impl ScriptDebts {
    /// The same debt is kept once.
    pub(super) fn owe(&mut self, owed: Owed) {
        let known = self
            .of(owed.session)
            .any(|(_, open)| open.owed.is_same(&owed));
        if known {
            return;
        }
        self.next = self.next.wrapping_add(1);
        self.open.insert(
            (owed.session, self.next),
            Open {
                owed,
                tried: false,
                item: None,
                failed: 0,
                failed_at_end: 0,
                payer: Weak::new(),
            },
        );
    }

    fn of(&self, session: GameSessionId) -> impl Iterator<Item = (&DebtKey, &Open)> {
        self.open.range((session, 0)..=(session, u64::MAX))
    }

    fn len(&self) -> usize {
        self.open.len()
    }

    fn debtors(&self) -> BTreeSet<GameSessionId> {
        self.open.keys().map(|(session, _)| *session).collect()
    }

    pub(super) fn next_due_us(&self) -> Option<u64> {
        self.open.values().map(|open| open.owed.due_us).min()
    }

    /// The debts that have waited longest come first.
    fn due(&self, now_us: u64, limit: usize) -> Vec<DebtKey> {
        let mut due: Vec<_> = self
            .open
            .iter()
            .filter(|(_, open)| open.owed.due_us <= now_us)
            .map(|(key, open)| (open.owed.due_us, *key))
            .collect();
        due.sort_unstable();
        due.into_iter().take(limit).map(|(_, key)| key).collect()
    }

    /// Two payers would run the scripts after the payment twice.
    fn lease(&mut self, key: DebtKey, now_us: u64) -> Lease {
        let Some(open) = self.open.get_mut(&key) else {
            return Lease::Gone;
        };
        if open.payer.strong_count() > 0 {
            open.owed.due_us = now_us.saturating_add(SECOND_US);
            return Lease::Busy;
        }
        let payer = Arc::new(());
        open.payer = Arc::downgrade(&payer);
        Lease::Yours {
            owed: open.owed.clone(),
            tried: open.tried,
            item: open.item,
            payer,
        }
    }

    /// Remember, before the payment starts, that it may be written.
    fn start(&mut self, key: DebtKey) {
        if let Some(open) = self.open.get_mut(&key) {
            open.tried = true;
        }
    }

    /// Remember the item before the write that names it. `None`: that write proved that it
    /// changed nothing.
    fn name_item(&mut self, key: DebtKey, item: Option<[u8; 16]>) {
        if let Some(open) = self.open.get_mut(&key) {
            open.item = item;
        }
    }

    fn close(&mut self, key: DebtKey) {
        self.open.remove(&key);
    }

    /// The debt stays open. The pause grows, and no number of tries ends it.
    fn put_off(&mut self, key: DebtKey, payment: Payment, now_us: u64) {
        let Some(open) = self.open.get_mut(&key) else {
            return;
        };
        if payment == Payment::Refused {
            // An earlier payment would have been found.
            open.tried = false;
        }
        open.failed = open.failed.saturating_add(1);
        let pause = if open.failed < QUICK_TRIES {
            SECOND_US
        } else {
            SLOW_US
        };
        open.owed.due_us = now_us.saturating_add(pause);
    }

    /// Whether an end still waits for this debt after one more failed try.
    fn holds_end(&mut self, key: DebtKey) -> bool {
        let Some(open) = self.open.get_mut(&key) else {
            return false;
        };
        open.failed_at_end = open.failed_at_end.saturating_add(1);
        matches!(open.owed.debt, Debt::Credit { .. }) || open.failed_at_end < ITEM_TRIES_AT_END
    }
}

/// What an end has to know of one debt.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AtEnd {
    Settled,
    Open,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    fn with_script_debts<T>(&self, change: impl FnOnce(&mut ScriptDebts) -> T) -> Option<T> {
        let mut scripts = self.states.quest_callbacks.scripts.lock().ok()?;
        Some(change(&mut scripts.debts))
    }

    /// The Channel's own pass, bounded by [`PAYMENTS_PER_PASS`].
    pub(in crate::gameplay_transport) async fn pay_due_script_debts(&self) {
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
            Debt::Exchange(from, to) => {
                of_items(Box::pin(self.exchange_worn(player, owed.command, (*from, *to))).await)
            }
            Debt::Drop(items) => {
                of_items(Box::pin(self.drop_worn(player, owed.command, *items, (key, item))).await)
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
    pub(super) fn name_debt_item(&self, key: DebtKey, item: Option<[u8; 16]>) -> bool {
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
            .callback_content()
            .iter()
            .find(|callback| callback.key == row)
        else {
            super::super::operator_event("event=quest_script_credit_lost reason=row");
            return Payment::Paid;
        };
        // What a lost answer wrote may be the very reason why the row says no now.
        if !tried {
            if self.copy_refuses(callback, owed.session).await {
                return Payment::Paid;
            }
            if !wearing.is_empty() {
                let Some(worn) = self.worn_equipment(owed.actor, owed.session).await else {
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
                super::super::operator_event("event=quest_script_debt_lost reason=session");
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
        if let Some(message) = &callback.success_message {
            self.states.chat.push_quest_feedback(owed.session, message);
        }
        self.run_credited_scripts((owed.actor, owed.session), owed.command, row)
            .await;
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

    async fn settle_script_debts_once(&self, session: GameSessionId, last: bool) -> AtEnd {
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
                super::super::operator_event(&format!(
                    "event=quest_script_debt_lost reason={lost}"
                ));
                self.with_script_debts(|debts| debts.close(key));
            }
        }
    }

    /// The session no longer owns its character, so nothing can be written for it any more.
    pub(in crate::gameplay_transport) fn close_script_debts(&self, session: GameSessionId) {
        let closed = self
            .with_script_debts(|debts| {
                let before = debts.len();
                debts.open.retain(|(owner, _), _| *owner != session);
                before - debts.len()
            })
            .unwrap_or_default();
        if closed > 0 {
            super::super::operator_event(&format!(
                "event=quest_script_debt_lost reason=session count={closed}"
            ));
        }
    }

    pub(in crate::gameplay_transport) fn script_debtors(&self) -> BTreeSet<GameSessionId> {
        self.with_script_debts(|debts| debts.debtors())
            .unwrap_or_default()
    }

    /// An unreadable ledger counts as one open debt.
    pub(in crate::gameplay_transport) fn open_script_debts(&self) -> usize {
        self.with_script_debts(|debts| debts.len()).unwrap_or(1)
    }
}

#[cfg(test)]
#[path = "script_debts_tests.rs"]
mod tests;
