pub use crate::chat_public_channels::ChatPanel;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Say,
    Whisper,
    Yell,
    Private,
    Guild,
}

// Local console preferences; changing tabs never discards received messages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ConsoleTab {
    #[default]
    All,
    Local,
    Private,
    Guild,
}
/// A channel the player opened on top of the fixed console tabs, as in the Global client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelTab {
    Room(oteryn_client_runtime::chat_public_channels::ChatRoom),
    Private(u16),
    Conversation(String),
    /// The guild channel, offered in the channel list to guild members.
    Guild,
    /// Another guild's channel this session was invited to as a guest (capability 656).
    GuildGuest([u8; 16]),
    /// Client-local views over messages the client already receives; they take no input.
    Loot,
    ServerLog,
    Npc,
}
impl ChannelTab {
    /// The tab caption.
    pub fn label(&self) -> String {
        match self {
            ChannelTab::Room(room) => crate::chat_public_channels::room_name(*room).to_owned(),
            ChannelTab::Private(id) => lfmt!("Channel {id}", id = id),
            ChannelTab::Conversation(name) => name.clone(),
            ChannelTab::Guild | ChannelTab::GuildGuest(_) => tr!("Guild").to_owned(),
            ChannelTab::Loot => tr!("Loot").to_owned(),
            ChannelTab::ServerLog => tr!("Server Log").to_owned(),
            ChannelTab::Npc => tr!("NPC").to_owned(),
        }
    }
    /// Loot, Server Log and NPC are receive-only: typed text goes to local chat instead.
    pub fn receive_only(&self) -> bool {
        matches!(self, Self::Loot | Self::ServerLog | Self::Npc)
    }
}
/// A channel tab to select once the server has confirmed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingFocus {
    Tab(ChannelTab),
    OwnChannel,
}
/// The console tab that cannot be closed: Local Chat, the Global client's default channel. It
/// shows every received line; the Local/Private/Guild views stay filters, not tabs.
const FIXED_TABS: [ConsoleTab; 1] = [ConsoleTab::All];
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ComposerMode {
    #[default]
    On,
    /// Keys go to the game until the player clicks into the chat input.
    Auto,
    Off,
    /// Chat Off opened for one message (Enter); it closes again after sending.
    Temporary,
}
impl ComposerMode {
    /// What the chat button and OTClient's `toggleChat` do: on and off. Chat Auto
    /// stays only for a character that already uses it.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::On,
            Self::On | Self::Auto | Self::Temporary => Self::Off,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Console {
    cleared: Vec<clear::Cutoff>,
    unread_local: bool,
    unread_channels: Vec<ChannelTab>,
    /// Whether the latest chat publication included sequences, if one has arrived.
    pub(super) sequences_available: Option<bool>,
    /// Sender and whether Local Chat was unread if no conversation opens for this receipt.
    pub(super) pending_private_receipts: std::collections::VecDeque<(String, bool)>,
    pub display: super::ConsoleDisplay,
    pub metadata: super::Metadata,
    pub presentation: super::Presentation,
    pub communication: CommunicationLists,
    pub tab: ConsoleTab,
    pub mirror: Option<ConsoleTab>,
    /// The channel tab the mirror shows, when it mirrors a channel rather than a fixed tab;
    /// it closes with that channel.
    pub mirror_channel: Option<ChannelTab>,
    pub mode: ComposerMode,
    /// Chat Auto: the player clicked into the input and it still holds the keyboard.
    pub auto_focus: bool,
    pub show_messages: bool,
    /// Server notices have a separate utility switch from the player transcript filter.
    pub show_server_messages: bool,
    pub filters: super::ConsoleFilters,
    pub notices: super::ConsoleNotices,
    /// The last status text was a loot report that the next one goes on with.
    pub loot_continues: bool,
    tab_filters: [bool; 4],
    /// Opened channel tabs after the fixed tabs, in opening order.
    pub channels: Vec<ChannelTab>,
    /// The selected channel tab; `None` while a fixed tab is selected.
    pub current: Option<ChannelTab>,
    pub focus: Option<PendingFocus>,
    /// Counts the tabs the player chose. A channel the server confirms after another choice
    /// opens its tab, but the draft stays with the tab the player is on.
    choices: u64,
    /// The choice at which the awaited channel was asked for.
    asked_at: Option<u64>,
    /// Rooms the server does not let this character into; a saved room is not asked for again.
    pub barred_rooms: oteryn_client_runtime::chat_public_channels::ChatRoomSet,
    /// Counts the drafts lost with a selected channel that the server ended. An editor holding
    /// text from an older count clears it, and that text is not sent.
    pub drafts: u64,
    /// Counts the lines that the client did not send, so the same reason is shown again.
    pub refusals: u64,
    /// The latest of them still has to leave the composer text ([`ChatPanel::discard_ended_draft`]).
    draft_ended: bool,
    /// The latest NPC conversation, kept for the NPC tab after the conversation closed.
    pub npc_lines: Vec<String>,
    /// How many lines the NPCs said so far.
    npc_serial: u64,
    /// The lines of the NPCs tab, the player's own among them.
    pub npc_log: Vec<NpcEntry>,
    /// How many of them this session has seen.
    pub npc_entries: u64,
    pub dialog: super::ChannelDialog,
    /// Capability 656: the guild chats this session was invited to.
    pub guests: crate::chat_guild_guest::GuestChats,
    /// Capability 495: the owner of each private channel, for its tab caption.
    pub owners: std::collections::BTreeMap<u16, String>,
    /// Capability 495: the participants of each private channel the character is in.
    pub participants: std::collections::BTreeMap<u16, Vec<String>>,
    /// Capability 495: join, leave and exclude notices in arrival order.
    pub channel_notices: Vec<crate::chat_channel_participants::NoticeLine>,
    /// For the serial of each of them, how many chat lines had arrived before it.
    pub(super) channel_notice_order: std::collections::BTreeMap<u64, u64>,
    /// Capability 494: the joined channels of the previous list.
    pub(super) joined_seen: std::collections::BTreeSet<u16>,
    /// Capability 495: the last notice taken.
    pub(super) notice_seen: u64,
    /// Capability 496: the highest line sequence taken.
    pub(super) sequence_seen: u64,
}
impl Default for Console {
    fn default() -> Self {
        Self {
            cleared: Vec::new(),
            unread_local: false,
            unread_channels: Vec::new(),
            sequences_available: None,
            pending_private_receipts: Default::default(),
            display: Default::default(),
            metadata: Default::default(),
            presentation: Default::default(),
            communication: Default::default(),
            tab: ConsoleTab::All,
            mirror: None,
            mirror_channel: None,
            mode: ComposerMode::On,
            auto_focus: false,
            show_messages: true,
            show_server_messages: true,
            filters: Default::default(),
            notices: Default::default(),
            loot_continues: false,
            tab_filters: [true; 4],
            channels: Vec::new(),
            current: None,
            focus: None,
            choices: 0,
            asked_at: None,
            barred_rooms: Default::default(),
            drafts: 0,
            refusals: 0,
            draft_ended: false,
            npc_lines: Vec::new(),
            npc_serial: 0,
            npc_log: Vec::new(),
            npc_entries: 0,
            dialog: Default::default(),
            guests: Default::default(),
            owners: Default::default(),
            participants: Default::default(),
            channel_notices: Vec::new(),
            channel_notice_order: Default::default(),
            joined_seen: Default::default(),
            notice_seen: 0,
            sequence_seen: 0,
        }
    }
}
impl Console {
    pub(super) fn reset_chat_history(&mut self) {
        self.cleared.clear();
        self.unread_local = false;
        self.unread_channels.clear();
        self.pending_private_receipts.clear();
    }
    /// Unread state for an opened channel, or for Local Chat when no channel is given.
    pub fn tab_unread(&self, channel: Option<&ChannelTab>) -> bool {
        channel.map_or(self.unread_local, |tab| self.unread_channels.contains(tab))
    }
    /// OTClient's `onTalk` drops the line of an ignored player when it arrives, so allowing the
    /// player later does not bring it back.
    pub fn judge_arrivals(&mut self, own_name: &str) {
        let lists = &self.communication;
        self.metadata.judge(|line| {
            !lists.visible(line)
                && !super::display::speaker(line)
                    .is_some_and(|name| name.eq_ignore_ascii_case(own_name))
        });
    }
    /// Record an incoming line at receipt time, while the current selection is known.
    pub fn receive_line(&mut self, line: &oteryn_client_runtime::chat::ChatLine, own_name: &str) {
        use oteryn_client_runtime::chat::ChatLine;
        if matches!(line, ChatLine::Dropped)
            || super::view::monster_talk(line)
            || super::display::speaker(line).is_some_and(|name| name.eq_ignore_ascii_case(own_name))
            || !self.communication.visible(line)
            || !self.presentation.shows(line)
        {
            return;
        }
        let visible = self.filters.visible(self.tab, line);
        if let Some(channel) = self
            .channels
            .iter()
            .filter(|tab| {
                // A guild nobody listed yet is a new invitation, never the own guild's channel.
                !matches!((tab, line), (ChannelTab::Guild, ChatLine::Guild(line))
                    if self.guests.unlisted == Some(line.guild_id))
            })
            .find(|tab| super::view::channel_line(self, tab, line, None))
        {
            if visible
                && self.current.as_ref() != Some(channel)
                && !self.unread_channels.contains(channel)
            {
                self.unread_channels.push(channel.clone());
            }
        } else {
            let local_unread = visible && (self.current.is_some() || self.tab != ConsoleTab::All);
            if self.sequences_available != Some(false)
                && self.filters.auto_private_tabs
                && let ChatLine::Private { speaker_name, .. } = line
            {
                // Even the first chat publication can open a conversation for this receipt.
                if self.pending_private_receipts.len()
                    == oteryn_client_runtime::chat::MAX_CHAT_LOG_LINES
                {
                    self.pending_private_receipts.pop_front();
                }
                self.pending_private_receipts
                    .push_back((speaker_name.clone(), local_unread));
            } else {
                self.unread_local |= local_unread;
            }
        }
    }
    pub fn select(&mut self, tab: ConsoleTab) {
        self.choices = self.choices.wrapping_add(1);
        self.tab_filters[self.tab as usize] = self.show_messages;
        self.tab = tab;
        self.current = None;
        self.show_messages = self.tab_filters[tab as usize];
        if tab == ConsoleTab::All {
            self.unread_local = false;
            for (_, local_unread) in &mut self.pending_private_receipts {
                *local_unread = false;
            }
        }
    }
    pub(super) fn has_conversation(&self, name: &str) -> bool {
        self.channels.iter().any(
            |tab| matches!(tab, ChannelTab::Conversation(open) if open.eq_ignore_ascii_case(name)),
        )
    }
    pub(super) fn finish_private_receipts(&mut self) {
        self.unread_local |= std::mem::take(&mut self.pending_private_receipts)
            .into_iter()
            .any(|(name, local_unread)| local_unread && !self.has_conversation(&name));
    }
    pub(super) fn mark_channel_unread(&mut self, tab: ChannelTab) {
        if self.current.as_ref() != Some(&tab)
            && self.channels.contains(&tab)
            && !self.unread_channels.contains(&tab)
        {
            self.unread_channels.push(tab);
        }
    }
    /// Retain a notice and notify the most specific open tab that displays it.
    pub fn push_notice(&mut self, class: super::NoticeClass, text: &str, received: u64) {
        self.notices.push(class, text, received);
        self.notices.place_last(self.metadata.arrived());
        self.mark_notice_unread(class);
    }

    /// Preserve the full typed loot message and notify its destination tab.
    pub fn push_party_loot(&mut self, text: &str, received: u64) {
        self.notices.push_party_loot(text, received);
        self.notices.place_last(self.metadata.arrived());
        self.mark_notice_unread(super::NoticeClass::Loot);
    }

    fn mark_notice_unread(&mut self, class: super::NoticeClass) {
        if !self.show_server_messages || !self.filters.shows_notice(class) {
            return;
        }
        if class == super::NoticeClass::Loot && self.channels.contains(&ChannelTab::Loot) {
            self.mark_channel_unread(ChannelTab::Loot);
        } else if self.channels.contains(&ChannelTab::ServerLog) {
            self.mark_channel_unread(ChannelTab::ServerLog);
        } else if self.shows_messages(ConsoleTab::All)
            && (self.current.is_some() || self.tab != ConsoleTab::All)
        {
            self.unread_local = true;
        }
    }
    /// The player asked for a channel that opens once the server confirms it.
    pub(super) fn await_channel(&mut self) {
        self.asked_at = Some(self.choices);
    }
    /// The channel asked for last opens beside the selected tab: nobody chose it now.
    pub fn await_in_background(&mut self) {
        self.asked_at = Some(self.choices.wrapping_sub(1));
    }
    pub fn forget_awaited(&mut self) {
        self.focus = None;
        self.asked_at = None;
    }
    /// Opens the tab of a confirmed channel, and selects it unless the player chose another
    /// tab since it was asked for.
    pub(super) fn channel_confirmed(&mut self, channel: ChannelTab) {
        if self
            .asked_at
            .take()
            .is_none_or(|asked| asked == self.choices)
        {
            self.open_channel(channel);
        } else if !self.channels.contains(&channel) {
            self.channels.push(channel);
        }
    }
    fn select_channel(&mut self, channel: ChannelTab) {
        self.unread_channels.retain(|tab| *tab != channel);
        if let ChannelTab::Conversation(name) = &channel {
            self.pending_private_receipts
                .retain(|(sender, _)| !sender.eq_ignore_ascii_case(name));
        }
        self.current = Some(channel);
    }
    /// Open a channel tab (once) and select it.
    pub fn open_channel(&mut self, channel: ChannelTab) {
        self.choices = self.choices.wrapping_add(1);
        if let Some(existing) = self.channels.iter().find(|tab| match (tab, &channel) {
            (ChannelTab::Conversation(open), ChannelTab::Conversation(name)) => {
                open.eq_ignore_ascii_case(name)
            }
            _ => **tab == channel,
        }) {
            self.select_channel(existing.clone());
        } else {
            self.channels.push(channel.clone());
            self.select_channel(channel);
        }
    }
    /// Close the selected channel tab and return to Local Chat, as OTClient's `removeTab`.
    /// The fixed tabs, the default channel among them, cannot be closed.
    pub fn close_current(&mut self) -> Option<ChannelTab> {
        let closed = self.current.take()?;
        let at = self.channels.iter().position(|tab| *tab == closed)?;
        self.channels.remove(at);
        self.unread_channels.retain(|tab| *tab != closed);
        self.cleared
            .retain(|cut| cut.channel.as_ref() != Some(&closed));
        self.select(ConsoleTab::All);
        self.close_mirror_of(&closed);
        Some(closed)
    }
    /// The server ended a channel: its tab closes, and a draft typed for the selected one is lost
    /// with it, so it never reaches the channel selected next.
    pub(crate) fn end_channel(&mut self, channel: &ChannelTab) {
        if self.current.as_ref() == Some(channel) {
            self.drafts = self.drafts.wrapping_add(1);
            self.draft_ended = true;
        }
        self.drop_channel(channel);
    }
    /// Close a channel tab, keeping the selection valid and the draft.
    pub fn drop_channel(&mut self, channel: &ChannelTab) {
        if self.current.as_ref() == Some(channel) {
            self.close_current();
        } else {
            self.channels.retain(|tab| tab != channel);
            self.unread_channels.retain(|tab| tab != channel);
            self.cleared
                .retain(|cut| cut.channel.as_ref() != Some(channel));
            self.close_mirror_of(channel);
        }
    }
    /// A mirror of a closed channel closes with it.
    fn close_mirror_of(&mut self, channel: &ChannelTab) {
        if self.mirror_channel.as_ref() == Some(channel) {
            self.close();
        }
    }
    /// Whether the log or its read-only copy shows this channel.
    #[must_use]
    pub fn shows_channel(&self, channel: &ChannelTab) -> bool {
        self.current.as_ref() == Some(channel)
            || self.mirror.is_some() && self.mirror_channel.as_ref() == Some(channel)
    }
    /// Mirror the selected tab, fixed or channel, read-only beside the console.
    pub fn mirror_current(&mut self) {
        self.mirror_tab(self.tab, self.current.clone());
    }
    /// Mirror this tab, selected or not.
    pub fn mirror_tab(&mut self, tab: ConsoleTab, channel: Option<ChannelTab>) {
        self.mirror = Some(tab);
        self.mirror_channel = channel;
    }
    /// Tab positions: the fixed tabs, then the opened channels.
    pub fn tab_count(&self) -> usize {
        FIXED_TABS.len() + self.channels.len()
    }
    pub fn tab_index(&self) -> usize {
        match &self.current {
            Some(current) => self
                .channels
                .iter()
                .position(|tab| tab == current)
                .map_or(0, |at| FIXED_TABS.len() + at),
            None => FIXED_TABS
                .iter()
                .position(|tab| *tab == self.tab)
                .unwrap_or(0),
        }
    }
    pub fn select_index(&mut self, index: usize) -> bool {
        self.choices = self.choices.wrapping_add(1);
        if let Some(tab) = FIXED_TABS.get(index) {
            self.select(*tab);
        } else if let Some(channel) = self
            .channels
            .get(index.wrapping_sub(FIXED_TABS.len()))
            .cloned()
        {
            self.select_channel(channel);
        } else {
            return false;
        }
        true
    }
    /// Tab captions in tab order: the fixed tabs, then the opened channels.
    pub fn tab_labels(&self) -> Vec<String> {
        let mut labels = vec![tr!("Local Chat").to_owned()];
        labels.extend(self.channels.iter().map(|tab| self.tab_label(tab)));
        labels
    }
    /// A tab's caption: a private channel whose owner the server named reads "<Owner>'s
    /// channel" (capability 495), every other tab as [`ChannelTab::label`].
    pub fn tab_label(&self, tab: &ChannelTab) -> String {
        match tab {
            ChannelTab::Private(id) => self.owners.get(id).map_or_else(
                || tab.label(),
                |owner| crate::chat_channel_participants::channel_label(owner),
            ),
            ChannelTab::GuildGuest(guild) => crate::chat_guild_guest::room(self, *guild)
                .map_or_else(|| tab.label(), |room| room.name.clone()),
            _ => tab.label(),
        }
    }
    /// The server owns which public rooms are open: mirror them as tabs, selecting the room
    /// that was asked for once it opened.
    pub fn sync_rooms(&mut self, rooms: oteryn_client_runtime::chat_public_channels::ChatRoomSet) {
        use oteryn_client_runtime::chat_public_channels::ChatRoom;
        for room in ChatRoom::ALL {
            let tab = ChannelTab::Room(room);
            if !rooms.contains(room) {
                self.end_channel(&tab);
            } else if !self.channels.contains(&tab) {
                self.channels.push(tab.clone());
            }
            if rooms.contains(room) && self.focus == Some(PendingFocus::Tab(tab.clone())) {
                self.focus = None;
                self.channel_confirmed(tab);
            }
        }
    }
    /// Private-channel tabs follow the channel list: a channel that is neither owned nor an
    /// invitation is gone.
    pub fn sync_private(
        &mut self,
        list: Option<&oteryn_client_runtime::chat_private_channel::ChatChannelList>,
    ) {
        let gone: Vec<ChannelTab> = self
            .channels
            .iter()
            .filter(|tab| {
                matches!(tab, ChannelTab::Private(id) if !list.is_some_and(|list| {
                    list.own_channel == Some(*id)
                        || list.invited.iter().any(|invite| invite.channel_id == *id)
                }))
            })
            .cloned()
            .collect();
        for tab in &gone {
            self.end_channel(tab);
        }
        if self.focus == Some(PendingFocus::OwnChannel)
            && let Some(id) = list.and_then(|list| list.own_channel)
        {
            self.focus = None;
            self.channel_confirmed(ChannelTab::Private(id));
        }
    }
    /// The kept NPC lines and how many lines arrived so far, repeated ones included.
    pub fn npc_replies(&self) -> (u64, &[String]) {
        (self.npc_serial, &self.npc_lines)
    }

    /// Puts a dragged channel tab in the place of another one. The fixed tab stays first, so a
    /// drop on it (`onto` is `None`) makes the dragged tab the first channel.
    pub fn move_channel(&mut self, moved: &ChannelTab, onto: Option<&ChannelTab>) {
        let at = |wanted: &ChannelTab| self.channels.iter().position(|tab| tab == wanted);
        if let (Some(from), Some(to)) = (at(moved), onto.map_or(Some(0), at)) {
            let tab = self.channels.remove(from);
            self.channels.insert(to, tab);
        }
    }
    /// Select the next (or previous) tab, wrapping around.
    pub fn cycle(&mut self, forward: bool) {
        let count = self.tab_count();
        let at = self.tab_index();
        self.select_index(if forward {
            (at + 1) % count
        } else {
            (at + count - 1) % count
        });
    }
    /// The rightmost third of the console is the mirror drop target.
    pub fn drop_tab(&mut self, tab: ConsoleTab, x: i32, width: i32) -> bool {
        if width <= 0 || x < width - width / 3 || x >= width {
            return false;
        }
        self.mirror = Some(tab);
        self.mirror_channel = None;
        true
    }
    pub fn shows_messages(&self, tab: ConsoleTab) -> bool {
        if tab == self.tab {
            self.show_messages
        } else {
            self.tab_filters[tab as usize]
        }
    }
    pub fn close(&mut self) {
        self.mirror = None;
        self.mirror_channel = None;
    }
    pub fn temporary_on(&mut self) {
        self.mode = ComposerMode::Temporary;
    }
    /// Whether typed keys belong to the chat input rather than to game hotkeys.
    pub fn can_send(&self) -> bool {
        match self.mode {
            ComposerMode::On | ComposerMode::Temporary => true,
            ComposerMode::Auto => self.auto_focus,
            ComposerMode::Off => false,
        }
    }
    /// Whether the input accepts a click: every mode except Off.
    pub fn accepts_input(&self) -> bool {
        self.mode != ComposerMode::Off
    }
    pub fn sent(&mut self) {
        if self.mode == ComposerMode::Temporary {
            self.mode = ComposerMode::Off;
        }
    }
}

impl ChatPanel {
    /// Clears the draft typed for a selected channel that the server ended, and says so.
    pub fn discard_ended_draft(&mut self) {
        if std::mem::take(&mut self.console.draft_ended) {
            self.text.clear();
            self.feedback = Some(tr!("The channel closed. Unsent text was discarded.").into());
        }
    }
    /// Whether that notice is still shown.
    #[must_use]
    pub fn draft_discarded(&self) -> bool {
        let notice = tr!("The channel closed. Unsent text was discarded.");
        self.feedback
            .as_ref()
            .is_some_and(|text| text.starts_with(notice))
    }
    /// Shows the answer to a sent line. Every request clears the feedback, so a notice found here
    /// came after the line: it stays, and a refusal, perhaps for another channel, follows it.
    pub fn show_answer(&mut self, refusal: Option<String>) {
        let notice = self
            .draft_discarded()
            .then(|| self.feedback.take())
            .flatten();
        self.feedback = match (notice, refusal) {
            (Some(notice), Some(refusal)) => Some(format!("{notice} {refusal}")),
            (notice, refusal) => notice.or(refusal),
        };
    }
    /// A scope handoff starts a new console on Local Chat. The counts go on from the old one, so
    /// nothing waits for an answer to a line the handoff dropped. A draft typed for the selected
    /// channel is lost with it, as is one for the NPC the player talked to; other text typed on a
    /// receive-only tab was for Local Chat and stays.
    pub fn follow_handoff(&mut self, old: &Self, talking_to_npc: bool) {
        self.scope = old.scope.wrapping_add(1);
        self.console.drafts = old.console.drafts;
        // The player's choice holds for the lines that arrive before the preferences are applied.
        self.console.filters = old.console.filters;
        self.console
            .communication
            .clone_from(&old.console.communication);
        if old.draft_discarded() {
            self.feedback.clone_from(&old.feedback);
        }
        if let Some(channel) = old
            .console
            .current
            .as_ref()
            .filter(|tab| !tab.receive_only() || talking_to_npc && **tab == ChannelTab::Npc)
        {
            self.console.current = Some(channel.clone());
            self.console.end_channel(channel);
            self.discard_ended_draft();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommunicationList {
    Ignore,
    Whitelist,
    Blacklist,
}
/// Player names as the player typed them, found in any case as OTClient's `isIgnored` does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameList(std::collections::BTreeMap<String, String>);
impl NameList {
    pub fn contains(&self, name: &str) -> bool {
        self.0.contains_key(&name.to_lowercase())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.values().map(String::as_str)
    }
    /// Keeps the first spelling of a name that is already listed.
    pub fn insert(&mut self, name: String) {
        self.0.entry(name.to_lowercase()).or_insert(name);
    }
    fn remove(&mut self, name: &str) {
        self.0.remove(&name.to_lowercase());
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommunicationLists {
    pub ignore_suspended: bool,
    pub whitelist_suspended: bool,
    pub block_private: bool,
    pub block_yells: bool,
    pub allow_vips: bool,
    pub vip_names: std::collections::BTreeSet<String>,
    pub ignored: NameList,
    pub whitelist: NameList,
    pub blacklist: NameList,
}
impl CommunicationLists {
    pub fn edit(&mut self, list: CommunicationList, name: &str, add: bool) -> bool {
        let name = name.trim();
        if name.is_empty() || name.len() > 120 || name.contains('\0') {
            return false;
        }
        let set = match list {
            CommunicationList::Ignore => &mut self.ignored,
            CommunicationList::Whitelist => &mut self.whitelist,
            CommunicationList::Blacklist => &mut self.blacklist,
        };
        if add {
            if set.len() >= 200 && !set.contains(name) {
                return false;
            }
            set.insert(name.to_owned());
        } else {
            set.remove(name);
        }
        true
    }
    fn exempt(&self, name: &str) -> bool {
        (!self.whitelist_suspended && self.whitelist.contains(name))
            || (self.allow_vips && self.vip_names.contains(name))
    }
    pub fn allows(&self, name: &str) -> bool {
        let name = name.trim().to_lowercase();
        self.exempt(&name)
            || ((self.ignore_suspended || !self.ignored.contains(&name))
                && !self.blacklist.contains(&name))
    }
    pub(super) fn allows_private(&self, speaker: &str) -> bool {
        if self.block_private {
            self.exempt(&speaker.trim().to_lowercase())
        } else {
            self.allows(speaker)
        }
    }
    pub fn visible(&self, line: &oteryn_client_runtime::chat::ChatLine) -> bool {
        use oteryn_client_runtime::chat::ChatLine;
        match line {
            ChatLine::Local {
                mode: oteryn_client_runtime::chat::ChatSpeechMode::Yell,
                speaker_name,
                ..
            } if self.block_yells => self.exempt(&speaker_name.trim().to_lowercase()),
            ChatLine::Private { speaker_name, .. } => self.allows_private(speaker_name),
            ChatLine::Local { speaker_name, .. }
            | ChatLine::Room { speaker_name, .. }
            | ChatLine::Party { speaker_name, .. } => self.allows(speaker_name),
            ChatLine::Guild(line) => self.allows(&line.speaker_name),
            ChatLine::PrivateChannel(line) => self.allows(&line.speaker_name),
            ChatLine::System { .. } | ChatLine::Dropped => true,
        }
    }
}

#[path = "state/clear.rs"]
mod clear;
#[path = "state/npc_log.rs"]
mod npc_log;
pub use npc_log::{NpcEntry, NpcSpeaker};
