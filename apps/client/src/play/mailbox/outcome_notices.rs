use super::logout::{ExchangeId, ExchangeSlot};
#[cfg(bevy_shell)]
use super::{PlayLink, lock};
use std::collections::BTreeMap;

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
}

impl Journal {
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

#[cfg(bevy_shell)]
impl PlayLink {
    pub(crate) fn terminal_outcomes(&self) -> String {
        let mut messages = lock(&self.mailbox)
            .connection
            .notices
            .confirmed
            .values()
            .cloned()
            .collect::<Vec<_>>();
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
        .collect::<Vec<_>>()
        .join("\n")
    }
}
