//! The WU26 chat extensions (capabilities 493-496) applied to the console. Every field of
//! [`ChatExtras`] is `None` while its capability is not selected, and the console then behaves
//! as before.
use super::{ChannelTab, ChatPanel, Console, ConsoleTab};
use crate::chat_channel_participants::{MAX_NOTICES, NoticeLine};
use oteryn_client_runtime::chat::ChatLine;
use oteryn_client_runtime::chat_private_channel::ChatChannelList;

/// What the session adds to the chat log, as the capabilities selected give it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatExtras {
    /// Capability 493: the recipient of each own echo, in step with the lines.
    pub recipients: Option<Vec<Option<String>>>,
    /// Capability 496: the sequence of each line, in step with the lines.
    pub sequences: Option<Vec<Option<u64>>>,
    /// Capability 494: the private channels the character is in.
    pub joined: Option<Vec<u16>>,
    /// Capability 495: the participants of each channel the character is in.
    pub participants: Option<Vec<(u16, Vec<String>)>>,
    /// Capability 495: the notices of the session.
    pub notices: Option<Vec<NoticeLine>>,
}

impl Console {
    /// Capability 494: open a tab for each private channel the character joined, once; the
    /// Join result opened its own, and a tab the player closed stays closed.
    pub fn sync_joined(&mut self, joined: &[u16]) {
        for id in crate::chat_joined_channels::newly_joined(&mut self.joined_seen, joined) {
            let tab = ChannelTab::Private(id);
            if !self.channels.contains(&tab) {
                self.channels.push(tab);
            }
        }
    }

    /// Capability 495: the owner of each channel (the own channel is the character's) and its
    /// participants.
    pub fn sync_participants(
        &mut self,
        own_name: &str,
        list: Option<&ChatChannelList>,
        participants: &[(u16, Vec<String>)],
    ) {
        self.owners.clear();
        if let Some(list) = list {
            if let Some(id) = list.own_channel.filter(|_| !own_name.is_empty()) {
                self.owners.insert(id, own_name.to_owned());
            }
            for invite in &list.invited {
                self.owners
                    .insert(invite.channel_id, invite.owner_name.clone());
            }
        }
        self.participants = participants.iter().cloned().collect();
    }

    /// Capability 495: keep the notices not taken yet.
    pub fn sync_notices(&mut self, notices: &[NoticeLine]) {
        let seen = self.notice_seen;
        for notice in notices.iter().filter(|notice| notice.serial > seen) {
            self.notice_seen = notice.serial;
            self.channel_notices.push(notice.clone());
            self.channel_notice_order
                .insert(notice.serial, self.metadata.arrived());
            if self.show_server_messages
                && self.shows_messages(ConsoleTab::Private)
                && self
                    .filters
                    .shows_participant_notice(notice, notice.channel_id)
            {
                self.mark_channel_unread(ChannelTab::Private(notice.channel_id));
            }
        }
        let surplus = self.channel_notices.len().saturating_sub(MAX_NOTICES);
        self.channel_notices.drain(..surplus);
        if let Some(first) = self.channel_notices.first() {
            self.channel_notice_order = self.channel_notice_order.split_off(&first.serial);
        }
    }

    /// The participant notices this private channel lists, as rows between its lines.
    pub fn participant_rows(&self, id: u16) -> Vec<super::NoticeRow> {
        self.channel_notices
            .iter()
            .filter(|notice| self.filters.shows_participant_notice(notice, id))
            .map(|notice| super::NoticeRow {
                class: super::NoticeClass::Status,
                text: format!(
                    "{}\n",
                    crate::chat_channel_participants::notice_text(notice)
                ),
                after: self
                    .channel_notice_order
                    .get(&notice.serial)
                    .copied()
                    .unwrap_or(u64::MAX),
            })
            .collect()
    }

    /// The notices the tab lists between its lines. Local Chat is for talk while the Server
    /// Log is open (OTClient's `displayMessage`).
    pub fn notice_rows(
        &self,
        tab: ConsoleTab,
        channel: Option<&ChannelTab>,
    ) -> Vec<super::NoticeRow> {
        use super::NoticeScope;
        if !self.show_server_messages {
            return Vec::new();
        }
        let combined = NoticeScope::Combined {
            loot_tab_open: self.channels.contains(&ChannelTab::Loot),
        };
        let scope = match channel {
            Some(ChannelTab::Loot) => NoticeScope::LootOnly,
            Some(ChannelTab::ServerLog) => combined,
            Some(ChannelTab::Private(id)) if self.shows_messages(ConsoleTab::Private) => {
                return self.participant_rows(*id);
            }
            None if tab == ConsoleTab::All
                && self.shows_messages(tab)
                && !self.channels.contains(&ChannelTab::ServerLog) =>
            {
                combined
            }
            _ => return Vec::new(),
        };
        self.notices.rows(self.filters, self.display, scope)
    }

    /// Capability 496: open a Conversation tab for each sender of a new private message.
    pub fn sync_conversations(
        &mut self,
        lines: &[ChatLine],
        sequences: &[Option<u64>],
        recipients: &[Option<String>],
    ) {
        let senders = crate::chat_line_sequence::new_senders(
            lines,
            sequences,
            recipients,
            &mut self.sequence_seen,
        );
        if !self.filters.auto_private_tabs {
            return;
        }
        for name in senders {
            if !self.has_conversation(&name) && self.communication.allows_private(&name) {
                let unread = self.filters.private_messages
                    && self.shows_messages(ConsoleTab::Private)
                    && self
                        .pending_private_receipts
                        .iter()
                        .any(|(sender, _)| sender.eq_ignore_ascii_case(&name));
                let tab = ChannelTab::Conversation(name);
                self.channels.push(tab.clone());
                if unread {
                    self.mark_channel_unread(tab);
                }
            }
        }
    }

    /// A new session starts its own sequences and notices.
    pub fn reset_extensions(&mut self) {
        self.reset_chat_history();
        self.owners.clear();
        self.participants.clear();
        self.channel_notices.clear();
        self.channel_notice_order.clear();
        self.joined_seen.clear();
        self.notice_seen = 0;
        self.sequence_seen = 0;
    }
}

impl ChatPanel {
    /// Takes the extensions of the capabilities selected; `lines` is already the log the
    /// extras belong to.
    pub fn apply_extras(
        &mut self,
        own_name: &str,
        list: Option<&ChatChannelList>,
        extras: ChatExtras,
    ) {
        self.recipients = extras.recipients.unwrap_or_default();
        if let Some(joined) = &extras.joined {
            self.console.sync_joined(joined);
        }
        if let Some(participants) = &extras.participants {
            self.console.sync_participants(own_name, list, participants);
        }
        if let Some(notices) = &extras.notices {
            self.console.sync_notices(notices);
        }
        self.console.sequences_available = Some(extras.sequences.is_some());
        if let Some(sequences) = &extras.sequences {
            self.console
                .sync_conversations(&self.lines, sequences, &self.recipients);
        }
        self.console.finish_private_receipts();
    }
}
