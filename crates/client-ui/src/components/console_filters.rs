use crate::chat::{ConsoleDisplay, ConsoleTab};
use oteryn_client_runtime::chat::ChatLine;
use std::collections::VecDeque;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsoleFilters {
    pub auto_private_tabs: bool,
    pub join_leave: bool,
    pub information: bool,
    pub events: bool,
    pub status: bool,
    /// What a hit, a heal or experience did to other players and creatures.
    pub others_status: bool,
    pub private_messages: bool,
    pub store: bool,
    pub private_tab: bool,
}
impl Default for ConsoleFilters {
    fn default() -> Self {
        Self {
            auto_private_tabs: false,
            join_leave: true,
            information: true,
            events: true,
            status: true,
            others_status: false,
            private_messages: true,
            store: true,
            private_tab: false,
        }
    }
}
impl ConsoleFilters {
    pub(super) fn shows_notice(self, class: NoticeClass) -> bool {
        match class {
            NoticeClass::Event => self.events,
            NoticeClass::Status | NoticeClass::Combat => self.status,
            NoticeClass::OthersCombat => self.others_status,
            NoticeClass::Store => self.store,
            NoticeClass::Loot | NoticeClass::Look => self.information,
            NoticeClass::Warning => true,
        }
    }
    pub fn shows_participant_notice(
        self,
        notice: &crate::chat_channel_participants::NoticeLine,
        channel: u16,
    ) -> bool {
        notice.channel_id == channel
            && (self.join_leave
                || notice.kind == crate::chat_channel_participants::NoticeKind::Excluded)
    }
    pub fn visible(self, tab: ConsoleTab, line: &ChatLine) -> bool {
        let private = matches!(line, ChatLine::Private { .. } | ChatLine::PrivateChannel(_));
        !private || (self.private_messages && !(self.private_tab && tab == ConsoleTab::All))
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeClass {
    Event,
    Status,
    /// The player's own hits, wounds, heals and experience.
    Combat,
    /// The same of the others around.
    OthersCombat,
    /// A server warning; no option hides it.
    Warning,
    /// What the player looked at.
    Look,
    Store,
    /// Loot results; they have their own tab and fold into the others while it is closed.
    Loot,
}
/// Which notices a console view lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeScope {
    /// Every notice, except loot while the Loot tab is open.
    Combined {
        loot_tab_open: bool,
    },
    LootOnly,
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Notice {
    class: NoticeClass,
    text: String,
    received: u64,
    serial: u64,
    /// How many chat lines had arrived before it: it reads after them.
    after: u64,
}
/// One displayed notice, its final line break included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeRow {
    pub class: NoticeClass,
    pub text: String,
    /// How many chat lines had arrived before it.
    pub after: u64,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConsoleNotices {
    serial: u64,
    entries: VecDeque<Notice>,
}
impl ConsoleNotices {
    pub fn push(&mut self, class: NoticeClass, text: &str, received: u64) {
        self.push_entry(class, text.chars().take(1024).collect(), received);
    }

    /// Display the complete text of an already validated party-loot notice.
    pub fn push_party_loot(&mut self, wire_text: &str, received: u64) {
        self.push_entry(NoticeClass::Loot, wire_text.to_owned(), received);
    }

    fn push_entry(&mut self, class: NoticeClass, text: String, received: u64) {
        const HISTORY_LIMIT: usize = 100;
        // A long fight must not push out the loot or the other messages.
        let budget = |class| match class {
            NoticeClass::Loot => 0,
            NoticeClass::Combat | NoticeClass::OthersCombat => 1,
            _ => 2,
        };
        let mut same_budget = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| budget(entry.class) == budget(class));
        if let Some((oldest, _)) = same_budget.next()
            && same_budget.nth(HISTORY_LIMIT - 2).is_some()
        {
            self.entries.remove(oldest);
        }
        self.serial = self.serial.saturating_add(1);
        self.entries.push_back(Notice {
            class,
            text,
            received,
            serial: self.serial,
            after: 0,
        });
    }
    /// The newest notice came after this many chat lines.
    pub(super) fn place_last(&mut self, after: u64) {
        if let Some(notice) = self.entries.back_mut() {
            notice.after = after;
        }
    }
    pub(super) fn serial(&self) -> u64 {
        self.serial
    }
    pub(super) fn retain_after(&mut self, serial: u64) {
        self.entries.retain(|entry| entry.serial > serial);
    }
    pub fn text(&self, filters: ConsoleFilters, display: ConsoleDisplay) -> String {
        self.scoped_text(
            filters,
            display,
            NoticeScope::Combined {
                loot_tab_open: false,
            },
        )
    }
    pub fn scoped_text(
        &self,
        filters: ConsoleFilters,
        display: ConsoleDisplay,
        scope: NoticeScope,
    ) -> String {
        self.rows(filters, display, scope)
            .into_iter()
            .map(|row| row.text)
            .collect()
    }
    /// The notices this view lists, oldest first. As in OTClient, only the colour tells
    /// their kind.
    pub fn rows(
        &self,
        filters: ConsoleFilters,
        display: ConsoleDisplay,
        scope: NoticeScope,
    ) -> Vec<NoticeRow> {
        self.entries
            .iter()
            .filter(|notice| {
                let loot = notice.class == NoticeClass::Loot;
                filters.shows_notice(notice.class)
                    && match scope {
                        NoticeScope::Combined { loot_tab_open } => !(loot_tab_open && loot),
                        NoticeScope::LootOnly => loot,
                    }
            })
            .map(|notice| NoticeRow {
                class: notice.class,
                text: format!("{}{}\n", display.timestamp(notice.received), notice.text),
                after: notice.after,
            })
            .collect()
    }
}
