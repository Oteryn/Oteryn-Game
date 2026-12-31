#[cfg(any(test, feature = "test-support", bevy_shell))]
use super::PlayLink;
use super::logout::{ExchangeId, ExchangeSlot};
use super::{Mailbox, SharedMailbox, lock};
use crate::play::feature_0195_weapon_proficiency::protocol::receipt::Character;
use oteryn_session::{ExchangeProgress, command_receipt::ReceiptKey};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Clone, Copy)]
pub(in crate::play) enum Family {
    Imbue,
    House,
    ItemMove,
}

impl Family {
    pub(in crate::play) fn advice(self) -> &'static str {
        match self {
            Self::Imbue => tr!(
                "Check the item before trying the imbuement again. The operation may have completed."
            ),
            Self::House => tr!(
                "Check the house before repeating the action. The change may have been applied."
            ),
            Self::ItemMove => {
                tr!("Check both locations before moving the item again. It may already have moved.")
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Summary {
    latest: ExchangeId,
    count: u32,
    confirmed_prefix: Option<(usize, usize)>,
}

#[derive(Debug, Default)]
pub(in crate::play) struct Journal {
    imbue: Option<Summary>,
    house: Option<Summary>,
    item_move: Option<Summary>,
    confirmed: BTreeMap<ExchangeSlot, String>,
    uncertain_receipts: [bool; 4],
    receipt_results: std::collections::VecDeque<String>,
    active_receipt: Option<ActiveReceipt>,
    support_receipts: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::play) enum Receipt {
    Sale,
    Sleep,
    Market,
    PartyHuntReset,
}

impl Receipt {
    pub(in crate::play) fn advice(self) -> &'static str {
        match self {
            Self::Sale => {
                tr!("Check your items and gold before selling again. The sale may have completed.")
            }
            Self::Sleep => tr!(
                "Check your offline training before trying to sleep again. Sleep may have started."
            ),
            Self::PartyHuntReset => {
                tr!("Refresh Party Hunt before resetting again. The reset may have completed.")
            }
            Self::Market => tr!(
                "Check your Market offers and history before trying again. The change may have completed."
            ),
        }
    }

    pub(in crate::play) fn pending(self, mailbox: &mut Mailbox) -> Vec<ReceiptKey> {
        let keys = mailbox
            .connection
            .proficiency_character
            .as_ref()
            .and_then(|owner| retained().get(&(owner.clone(), self)).cloned())
            .unwrap_or_default();
        if !keys.is_empty() {
            mailbox.connection.notices.uncertain_receipt(self);
            mailbox.chat.feedback = Some(self.advice().into());
        }
        keys
    }

    pub(in crate::play) fn resolve(self, mailbox: &mut Mailbox, key: ReceiptKey) -> bool {
        let Some(owner) = mailbox.connection.proficiency_character.as_ref() else {
            return false;
        };
        let mut retained = retained();
        let std::collections::btree_map::Entry::Occupied(mut entry) =
            retained.entry((owner.clone(), self))
        else {
            return false;
        };
        let keys = entry.get_mut();
        let Some(index) = keys.iter().position(|pending| *pending == key) else {
            return false;
        };
        keys.remove(index);
        if keys.is_empty() {
            entry.remove();
            mailbox.connection.notices.uncertain_receipts[self as usize] = false;
        }
        true
    }

    pub(in crate::play) fn report(mailbox: &mut Mailbox, message: impl Into<String>) {
        let message = message.into();
        mailbox
            .connection
            .notices
            .receipt_results
            .push_back(message.clone());
        mailbox.chat.feedback = Some(message);
    }
}

type Retained = BTreeMap<(Character, Receipt), Vec<ReceiptKey>>;

fn retained() -> std::sync::MutexGuard<'static, Retained> {
    static RECEIPTS: Mutex<Retained> = Mutex::new(BTreeMap::new());
    RECEIPTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug)]
struct ActiveReceipt {
    receipt: Receipt,
    key: ReceiptKey,
    progress: ExchangeProgress,
}

/// The terminal owner can settle the first-write state before it cancels the worker.
pub(in crate::play) struct Attempt {
    shared: SharedMailbox,
    key: ReceiptKey,
    settled: bool,
}

impl Attempt {
    pub(in crate::play) fn new(
        shared: &SharedMailbox,
        receipt: Receipt,
        key: ReceiptKey,
        progress: ExchangeProgress,
    ) -> Self {
        let mut mailbox = lock(shared);
        if !mailbox.terminal_claimed() {
            mailbox.connection.notices.active_receipt = Some(ActiveReceipt {
                receipt,
                key,
                progress,
            });
        }
        Self {
            shared: shared.clone(),
            key,
            settled: false,
        }
    }

    pub(in crate::play) fn settle(&mut self) {
        self.settled = true;
        self.clear(&mut lock(&self.shared));
    }

    pub(in crate::play) fn settle_in(&mut self, mailbox: &mut Mailbox) {
        self.settled = true;
        self.clear(mailbox);
    }

    fn clear(&self, mailbox: &mut Mailbox) {
        let slot = &mut mailbox.connection.notices.active_receipt;
        if slot.as_ref().is_some_and(|active| active.key == self.key) {
            *slot = None;
        }
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        if self.settled {
            return;
        }
        let mut mailbox = lock(&self.shared);
        if mailbox
            .connection
            .notices
            .active_receipt
            .as_ref()
            .is_some_and(|active| active.key == self.key)
        {
            mailbox.finish_receipt_attempt();
        }
    }
}

impl super::Outbox {
    /// The server left a receipt lookup without an answer and play goes on.
    pub(in crate::play) fn receipt_unanswered(&self, error: &oteryn_session::SessionError) -> bool {
        matches!(
            error,
            oteryn_session::SessionError::LogoutInterrupted { .. }
        ) && !self.logout_pending()
    }
}

impl Mailbox {
    pub(super) fn finish_receipt_attempt(&mut self) {
        let Some(active) = self.connection.notices.active_receipt.take() else {
            return;
        };
        if active.progress.command_id() != Some(active.key.original_command_id.get()) {
            return;
        }
        self.connection.notices.uncertain_receipt(active.receipt);
        self.chat.feedback = Some(active.receipt.advice().into());
        if let Some(owner) = self.connection.proficiency_character.clone() {
            retained()
                .entry((owner, active.receipt))
                .or_default()
                .push(active.key);
        }
    }

    pub(in crate::play) fn surface_previous_resume_advice(&mut self) {
        let Some(owner) = self.connection.proficiency_character.clone() else {
            return;
        };
        for receipt in [Receipt::Market, Receipt::PartyHuntReset] {
            if retained().remove(&(owner.clone(), receipt)).is_some() {
                Receipt::report(self, receipt.advice());
            }
        }
    }
}

impl Journal {
    pub(in crate::play) fn confirm_support(&mut self, message: &str) {
        self.support_receipts.push(message.into());
    }

    pub(in crate::play) fn uncertain_receipt(&mut self, receipt: Receipt) {
        self.uncertain_receipts[receipt as usize] = true;
    }

    pub(in crate::play) fn confirm(&mut self, slot: ExchangeSlot, message: impl Into<String>) {
        let message = message.into();
        if !message.is_empty() {
            self.confirmed.insert(slot, message);
        }
    }

    pub(in crate::play) fn confirm_bulk(
        &mut self,
        prefix: usize,
        total: usize,
        refusal: Option<&str>,
    ) {
        let mut message = lfmt!(
            "Moved {}. {} remaining.",
            prefix,
            total.saturating_sub(prefix)
        );
        if let Some(refusal) = refusal {
            message.push(' ');
            message.push_str(refusal);
        }
        self.confirm(ExchangeSlot::ItemMove, message);
    }

    pub(in crate::play) fn record(
        &mut self,
        family: Family,
        id: ExchangeId,
        confirmed_prefix: Option<(usize, usize)>,
    ) {
        if confirmed_prefix.is_some() {
            // The uncertainty message already includes the verified bulk prefix.
            self.confirmed.remove(&ExchangeSlot::ItemMove);
        }
        let slot = match family {
            Family::Imbue => &mut self.imbue,
            Family::House => &mut self.house,
            Family::ItemMove => &mut self.item_move,
        };
        let summary = slot.get_or_insert(Summary {
            latest: id,
            count: 0,
            confirmed_prefix,
        });
        summary.count = summary.count.saturating_add(1);
        if id >= summary.latest {
            summary.latest = id;
            summary.confirmed_prefix = confirmed_prefix;
        }
    }
}

#[cfg(any(test, feature = "test-support", bevy_shell))]
impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn take_live_receipt_results(&self) -> Option<String> {
        let mut mailbox = lock(&self.mailbox);
        let notices = &mailbox.connection.notices;
        if mailbox.terminal_claimed() || notices.receipt_results.is_empty() {
            return None;
        }
        let messages = std::mem::take(&mut mailbox.connection.notices.receipt_results);
        if mailbox
            .chat
            .feedback
            .as_ref()
            .is_some_and(|text| messages.contains(text))
        {
            mailbox.chat.feedback = None;
        }
        Some(messages.into_iter().collect::<Vec<_>>().join("\n"))
    }

    #[cfg(bevy_shell)]
    pub fn present_receipt_results_in_chat(&self) {
        use oteryn_client_ui::chat::{ChannelTab, ConsoleTab};
        let mut mailbox = lock(&self.mailbox);
        if mailbox.terminal_claimed() {
            return;
        }
        if mailbox
            .chat
            .feedback
            .as_ref()
            .is_some_and(|text| mailbox.connection.notices.receipt_results.contains(text))
        {
            mailbox.chat.feedback = None;
        }
        let console = &mailbox.chat.console;
        // The Server Log takes them while it is open, Local Chat otherwise.
        let listed = console.channels.contains(&ChannelTab::ServerLog)
            || (console.current.is_none()
                && console.tab == ConsoleTab::All
                && console.show_messages);
        if !console.filters.status || !console.show_server_messages || !listed {
            return;
        }
        let messages = std::mem::take(&mut mailbox.connection.notices.receipt_results);
        let received = crate::play::feature_0007_chat::view::clock::local_seconds();
        for message in messages {
            mailbox.chat.console.push_notice(
                oteryn_client_ui::chat::NoticeClass::Status,
                &message,
                received,
            );
        }
    }

    pub fn terminal_outcomes(&self) -> String {
        let mut messages = {
            let mailbox = lock(&self.mailbox);
            let notices = &mailbox.connection.notices;
            notices
                .confirmed
                .values()
                .chain(&notices.receipt_results)
                .chain(&notices.support_receipts)
                .cloned()
                .collect::<Vec<_>>()
        };
        let advice = self.outcome_advice();
        if !advice.is_empty() {
            messages.push(advice);
        }
        messages.join("\n")
    }

    #[cfg(bevy_shell)]
    pub fn imbue_outcome_notice(&self) -> Option<&'static str> {
        lock(&self.mailbox)
            .connection
            .notices
            .imbue
            .map(|_| Family::Imbue.advice())
    }

    pub fn outcome_advice(&self) -> String {
        let mailbox = lock(&self.mailbox);
        let notices = &mailbox.connection.notices;
        [
            notices.imbue.map(|_| Family::Imbue.advice().to_owned()),
            notices.house.map(|_| Family::House.advice().to_owned()),
            notices.item_move.map(|summary| {
                let mut text = Family::ItemMove.advice().to_owned();
                if let Some((prefix, total)) = summary.confirmed_prefix {
                    text.push(' ');
                    text.push_str(&lfmt!(
                        "Moved {}. {} remaining.",
                        prefix,
                        total.saturating_sub(prefix)
                    ));
                }
                text
            }),
        ]
        .into_iter()
        .flatten()
        .chain(
            [
                Receipt::Sale,
                Receipt::Sleep,
                Receipt::Market,
                Receipt::PartyHuntReset,
            ]
            .into_iter()
            .filter(|receipt| notices.uncertain_receipts[*receipt as usize])
            .map(|receipt| receipt.advice().to_owned()),
        )
        .collect::<Vec<_>>()
        .join("\n")
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
mod tests {
    use super::*;

    #[test]
    fn receipt_notices_queue_and_are_drained_by_live_presentation() {
        let (link, _, outbox) = crate::play::play_channel();
        {
            let mut mailbox = lock(&outbox.0);
            Receipt::report(&mut mailbox, "Sold 3 units");
            Receipt::report(&mut mailbox, "Sold 4 units");
            Receipt::report(&mut mailbox, "Offline training started");
        }
        let queued = link.terminal_outcomes();
        assert!(queued.contains("Sold 3 units"));
        assert!(queued.contains("Sold 4 units"));
        assert!(queued.contains("Offline training started"));
        let shown = link.take_live_receipt_results().unwrap_or_default();
        for text in ["Sold 3 units", "Sold 4 units", "Offline training started"] {
            assert_eq!(shown.matches(text).count(), 1);
            assert!(!link.terminal_outcomes().contains(text));
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl super::Outbox {
    pub fn report_test_receipts(&self) {
        let mut mailbox = lock(&self.0);
        Receipt::report(&mut mailbox, "Sold 3 units for 36 gold");
        Receipt::report(&mut mailbox, "Offline training started");
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl PlayLink {
    pub fn fixture_uncertain_sale(&self) {
        lock(&self.mailbox)
            .connection
            .notices
            .uncertain_receipt(Receipt::Sale);
    }
}
