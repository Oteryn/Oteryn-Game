//! What the quest scripts owe their players: due credits and the changes of worn items.
//!
//! A debt lives in Channel memory only while somebody will settle it. The Channel tries it again
//! as long as the session lives, first every second and later more slowly. The end of the
//! session and the planned stop settle it before the session gives its character up. Every try
//! has the same durable command, so a payment whose answer was lost is found again.
use super::*;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::quest_state::QuestTransitionOutcome;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Weak};

pub const SECOND_US: u64 = 1_000_000;
/// This many tries come every second.
pub const QUICK_TRIES: u32 = 30;
/// The pause of a debt that is still open after them.
pub const SLOW_US: u64 = 30 * SECOND_US;
/// After this many tries at an end, a change of a worn item holds the player no longer. He still
/// has the item, so nothing that was his is lost.
pub const ITEM_TRIES_AT_END: u8 = 10;

/// What a script owes a player.
#[derive(Clone, Debug)]
pub enum Debt {
    Credit {
        callback: String,
        /// The player has to wear one of these, or nothing is asked.
        wearing: &'static [String],
    },
    /// The first of these worn items becomes the second.
    Exchange(&'static str, &'static str),
    RestoreHomecoming([u8; 16]),
    /// One of these worn items falls to the ground.
    Drop(&'static [String]),
}

#[derive(Clone)]
pub struct Owed {
    pub debt: Debt,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub command: CommandRef,
    pub due_us: u64,
}

impl Owed {
    /// Both have one durable receipt.
    pub fn is_same(&self, other: &Self) -> bool {
        self.session == other.session
            && self.command == other.command
            && match (&self.debt, &other.debt) {
                (Debt::Credit { callback: one, .. }, Debt::Credit { callback: two, .. }) => {
                    one == two
                }
                (Debt::Exchange(from, to), Debt::Exchange(old, new)) => (from, to) == (old, new),
                (Debt::RestoreHomecoming(one), Debt::RestoreHomecoming(two)) => one == two,
                (Debt::Drop(one), Debt::Drop(two)) => one == two,
                _ => false,
            }
    }
}

/// The answer to one try.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Payment {
    /// Nothing is left to do.
    Paid,
    /// The rules of the row said no, and nothing is written. It may be paid later.
    Refused,
    /// Somebody was busy, or the answer was lost.
    Later,
}

impl Payment {
    pub fn of_transition(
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

pub type DebtKey = (GameSessionId, u64);

pub struct Open {
    pub owed: Owed,
    /// A payment has started, so its answer may be lost.
    pub tried: bool,
    /// The worn item that an earlier try named. The answer to that try may be lost, so its
    /// receipt is read before another item is looked for.
    pub item: Option<[u8; 16]>,
    pub failed: u32,
    pub failed_at_end: u8,
    /// Alive while somebody pays.
    pub payer: Weak<()>,
}

/// The right to pay one debt.
pub enum Lease {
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
pub struct ScriptDebts {
    pub open: BTreeMap<DebtKey, Open>,
    next: u64,
}

impl ScriptDebts {
    /// The same debt is kept once.
    pub fn owe(&mut self, owed: Owed) {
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

    pub fn of(&self, session: GameSessionId) -> impl Iterator<Item = (&DebtKey, &Open)> {
        self.open.range((session, 0)..=(session, u64::MAX))
    }

    pub fn len(&self) -> usize {
        self.open.len()
    }

    pub fn debtors(&self) -> BTreeSet<GameSessionId> {
        self.open.keys().map(|(session, _)| *session).collect()
    }

    pub fn next_due_us(&self) -> Option<u64> {
        self.open.values().map(|open| open.owed.due_us).min()
    }

    /// The debts that have waited longest come first.
    pub fn due(&self, now_us: u64, limit: usize) -> Vec<DebtKey> {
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
    pub fn lease(&mut self, key: DebtKey, now_us: u64) -> Lease {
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
    pub fn start(&mut self, key: DebtKey) {
        if let Some(open) = self.open.get_mut(&key) {
            open.tried = true;
        }
    }

    /// Remember the item before the write that names it. `None`: that write proved that it
    /// changed nothing.
    pub fn name_item(&mut self, key: DebtKey, item: Option<[u8; 16]>) {
        if let Some(open) = self.open.get_mut(&key) {
            open.item = item;
        }
    }

    pub fn close(&mut self, key: DebtKey) {
        self.open.remove(&key);
    }

    /// The debt stays open. The pause grows, and no number of tries ends it.
    pub fn put_off(&mut self, key: DebtKey, payment: Payment, now_us: u64) {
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
    pub fn holds_end(&mut self, key: DebtKey) -> bool {
        let Some(open) = self.open.get_mut(&key) else {
            return false;
        };
        open.failed_at_end = open.failed_at_end.saturating_add(1);
        matches!(open.owed.debt, Debt::Credit { .. }) || open.failed_at_end < ITEM_TRIES_AT_END
    }
}

impl crate::gameplay_transport::AdmissionOwners<'_, '_, '_> {
    /// The session no longer owns its character, so nothing can be written for it any more.
    pub fn close_script_debts(&self, session: GameSessionId) {
        let closed = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .map(|mut scripts| {
                let debts = &mut scripts.debts;
                let before = debts.len();
                debts.open.retain(|(owner, _), _| *owner != session);
                before - debts.len()
            })
            .unwrap_or_default();
        if closed > 0 {
            crate::gameplay_transport::operator_event(&format!(
                "event=quest_script_debt_lost reason=session count={closed}"
            ));
        }
    }
}
