#[cfg(bevy_shell)]
use super::PlayLink;
use super::logout::ExchangeId;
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
    confirmed: [Option<String>; 3],
    uncertain_receipts: [bool; 4],
    receipt_result: [Option<String>; 4],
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

    pub(in crate::play) fn report(self, mailbox: &mut Mailbox, message: impl Into<String>) {
        let message = message.into();
        mailbox.connection.notices.receipt_result[self as usize] = Some(message.clone());
        #[cfg(bevy_shell)]
        mailbox.window_notice(
            crate::play::feature_local_text_messages::view::NoticeKind::System,
            message.clone(),
        );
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

/// A dropped worker can leave an uncertain command only after its first write.
pub(in crate::play) struct Attempt {
    shared: SharedMailbox,
    receipt: Receipt,
    key: ReceiptKey,
    progress: ExchangeProgress,
    settled: bool,
}

impl Attempt {
    pub(in crate::play) fn new(
        shared: &SharedMailbox,
        receipt: Receipt,
        key: ReceiptKey,
        progress: ExchangeProgress,
    ) -> Self {
        Self {
            shared: shared.clone(),
            receipt,
            key,
            progress,
            settled: false,
        }
    }

    pub(in crate::play) fn settle(&mut self) {
        self.settled = true;
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        if self.settled || self.progress.command_id() != Some(self.key.original_command_id.get()) {
            return;
        }
        let mut mailbox = lock(&self.shared);
        mailbox.connection.notices.uncertain_receipt(self.receipt);
        mailbox.chat.feedback = Some(self.receipt.advice().into());
        if matches!(self.receipt, Receipt::Sale | Receipt::Sleep)
            && let Some(owner) = mailbox.connection.proficiency_character.clone()
        {
            retained()
                .entry((owner, self.receipt))
                .or_default()
                .push(self.key);
        }
    }
}

impl Journal {
    pub(in crate::play) fn uncertain_receipt(&mut self, receipt: Receipt) {
        self.uncertain_receipts[receipt as usize] = true;
    }

    pub(in crate::play) fn confirm(&mut self, family: Family, message: impl Into<String>) {
        self.confirmed[family as usize] = Some(message.into());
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
        self.confirm(Family::ItemMove, message);
    }

    pub(in crate::play) fn record(
        &mut self,
        family: Family,
        id: ExchangeId,
        confirmed_prefix: Option<(usize, usize)>,
    ) {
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

#[cfg(bevy_shell)]
impl PlayLink {
    pub(crate) fn terminal_outcomes(&self) -> String {
        let mut messages = {
            let mailbox = lock(&self.mailbox);
            let notices = &mailbox.connection.notices;
            notices
                .confirmed
                .iter()
                .chain(&notices.receipt_result)
                .flatten()
                .cloned()
                .collect::<Vec<_>>()
        };
        let advice = self.outcome_advice();
        if !advice.is_empty() {
            messages.push(advice);
        }
        messages.join("\n")
    }

    pub(crate) fn imbue_outcome_notice(&self) -> Option<&'static str> {
        lock(&self.mailbox)
            .connection
            .notices
            .imbue
            .map(|_| Family::Imbue.advice())
    }

    pub(crate) fn outcome_advice(&self) -> String {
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
