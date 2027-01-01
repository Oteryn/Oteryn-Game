use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, SharedMailbox, lock},
};
use oteryn_client_ui::chat::{ChannelEntry, CommunicationList, ComposerMode, ConsoleTab};
use std::path::Path;

impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn chat_clear_transcript(
        &self,
        scope: u64,
        tab: ConsoleTab,
        channel: Option<&oteryn_client_ui::chat::ChannelTab>,
    ) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.chat;
        if panel.scope == scope
            && panel.console.tab == tab
            && panel.console.current.as_ref() == channel
        {
            panel.clear_current_transcript();
        }
    }
    /// PreviousChannel / NextChannel: cycle the console tabs.
    pub fn chat_channel_cycle(&self, forward: bool) {
        lock(&self.mailbox).chat.console.cycle(forward);
    }
    #[cfg(bevy_shell)]
    pub fn chat_select_channel(&self, channel: &oteryn_client_ui::chat::ChannelTab) {
        let mut mailbox = lock(&self.mailbox);
        let console = &mut mailbox.chat.console;
        if let Some(index) = console.channels.iter().position(|tab| tab == channel) {
            console.select_index(index + console.tab_count() - console.channels.len());
        }
    }
    /// A channel tab dropped on another tab, or on the fixed one (`None`).
    #[cfg(bevy_shell)]
    pub fn chat_move_channel(
        &self,
        moved: &oteryn_client_ui::chat::ChannelTab,
        onto: Option<&oteryn_client_ui::chat::ChannelTab>,
    ) {
        lock(&self.mailbox).chat.console.move_channel(moved, onto);
    }
    /// The rows of the channel list (Ctrl+O) the server currently offers.
    pub fn chat_channel_entries(&self) -> Vec<ChannelEntry> {
        let mailbox = lock(&self.mailbox);
        oteryn_client_ui::chat::channel_entries(
            mailbox.chat_private.list.as_ref(),
            mailbox.chat_public.rooms,
        )
    }
    /// The channel list as text, one row per channel.
    pub fn chat_channel_list_text(&self) -> String {
        let entries = self.chat_channel_entries();
        oteryn_client_ui::chat::channel_list_text(&entries, &lock(&self.mailbox).chat.console)
    }
    /// The rows of the channel list dialog: the server's channels, then the local tabs.
    pub fn chat_dialog_entries(&self) -> Vec<ChannelEntry> {
        dialog_entries(&lock(&self.mailbox))
    }
    /// OpenChannelList (Ctrl+O): show the channel list dialog next to the console.
    pub fn chat_channel_dialog_open(&self) {
        {
            let mut mailbox = lock(&self.mailbox);
            mailbox.chat.console.dialog.show();
            mailbox.chat.console.guests.refresh();
        }
        self.open_chat();
    }
    /// The dialog's state and one caption per row.
    pub fn chat_channel_dialog(&self) -> (oteryn_client_ui::chat::ChannelDialog, Vec<String>) {
        let entries = self.chat_dialog_entries();
        let mailbox = lock(&self.mailbox);
        (
            mailbox.chat.console.dialog.clone(),
            oteryn_client_ui::chat::dialog_rows(&entries, &mailbox.chat.console),
        )
    }
    /// A row was selected in the dialog.
    pub fn chat_channel_dialog_select(&self, index: usize) {
        let rows = self.chat_dialog_entries().len();
        lock(&self.mailbox).chat.console.dialog.select(index, rows);
    }
    /// The private-message name box changed.
    pub fn chat_channel_dialog_name(&self, name: &str) {
        lock(&self.mailbox).chat.console.dialog.set_name(name);
    }
    pub fn chat_channel_dialog_cancel(&self) {
        lock(&self.mailbox).chat.console.dialog.hide();
    }
    /// Open what the dialog selected, or the private-message tab of the typed name.
    pub fn chat_channel_dialog_confirm(&self) -> bool {
        dialog_confirm(&mut lock(&self.mailbox), &self.commands)
    }
    /// The same for the entry that the desktop dialog highlights. The server can replace the list
    /// after it was drawn, so an entry that is gone opens nothing, never its successor.
    #[cfg(bevy_shell)]
    pub fn chat_channel_dialog_confirm_entry(&self, entry: Option<&ChannelEntry>) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.chat.console.dialog.name.trim().is_empty() {
            let rows = dialog_entries(&mailbox);
            let Some(index) = entry.and_then(|entry| rows.iter().position(|row| row == entry))
            else {
                return false;
            };
            mailbox.chat.console.dialog.select(index, rows.len());
        }
        dialog_confirm(&mut mailbox, &self.commands)
    }
    /// OpenHelpChannel.
    pub fn chat_open_help(&self) {
        self.chat_channel_command(|mailbox| {
            oteryn_client_ui::chat::open_help(&mut mailbox.chat, &mut mailbox.chat_public)
        });
    }
    /// CloseCurrentChannel: private-message tabs close locally, rooms and private channels
    /// are left on the server.
    pub fn chat_close_current(&self) {
        self.chat_channel_command(|mailbox| {
            oteryn_client_ui::chat::close_current(
                &mut mailbox.chat,
                &mut mailbox.chat_public,
                &mut mailbox.chat_private,
            )
        });
    }
    /// Closes one channel tab, as the "Close" entry of its menu.
    #[cfg(bevy_shell)]
    pub fn chat_close_channel(&self, tab: &oteryn_client_ui::chat::ChannelTab) {
        self.chat_channel_command(|mailbox| {
            if !mailbox.chat.console.channels.contains(tab) {
                return None;
            }
            oteryn_client_ui::chat::close_channel(
                &mut mailbox.chat,
                &mut mailbox.chat_public,
                &mut mailbox.chat_private,
                tab.clone(),
            )
        });
    }
    /// Open the channel a channel-list row names.
    pub fn chat_open_entry(&self, entry: &ChannelEntry) {
        open_channel_entry(&mut lock(&self.mailbox), &self.commands, entry);
    }
    /// Open a private-message tab for a player name.
    pub fn chat_open_conversation(&self, name: &str) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let own = &mailbox.party.own_character_name;
        if !own.is_empty() && own.eq_ignore_ascii_case(name.trim()) {
            mailbox.chat.feedback =
                Some(tr!("You cannot create a private chat channel with yourself.").into());
            return false;
        }
        oteryn_client_ui::chat::open_conversation(&mut mailbox.chat, name)
    }
    pub(in crate::play) fn chat_close_room(&self, room: oteryn_session::ChatRoom) {
        self.chat_channel_command(|mailbox| {
            oteryn_client_ui::chat::close_room(&mut mailbox.chat, &mut mailbox.chat_public, room)
        });
    }
    fn chat_channel_command(
        &self,
        command: impl FnOnce(&mut Mailbox) -> Option<oteryn_session::ChatIntent>,
    ) {
        channel_command(&mut lock(&self.mailbox), &self.commands, command);
    }
    pub fn chat_console_tab(&self, tab: ConsoleTab) {
        select(&mut lock(&self.mailbox), tab);
    }
    pub fn chat_console_drop(&self, tab: ConsoleTab, x: i32, width: i32) -> bool {
        drop_tab(&mut lock(&self.mailbox), tab, x, width)
    }
    /// Mirrors the selected tab, a channel tab with its own identity, read-only beside the
    /// console. Refused while the console is closed.
    pub fn chat_console_mirror(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.chat.open {
            return false;
        }
        mailbox.chat.console.mirror_current();
        true
    }
    /// Mirrors one tab, as the entry of its menu; it need not be the selected one.
    #[cfg(bevy_shell)]
    pub fn chat_console_mirror_tab(
        &self,
        tab: ConsoleTab,
        channel: Option<oteryn_client_ui::chat::ChannelTab>,
    ) {
        lock(&self.mailbox).chat.console.mirror_tab(tab, channel);
    }
    /// Closes the read-only mirror; the original console stays.
    pub fn chat_console_mirror_close(&self) {
        lock(&self.mailbox).chat.console.close();
    }
    pub fn chat_console_filter(&self) {
        toggle_filter(&mut lock(&self.mailbox));
    }
    pub fn chat_console_mode(&self) {
        cycle_mode(&mut lock(&self.mailbox));
    }
    /// Sets the chat mode, as restored from the character's preferences.
    pub fn chat_set_mode(&self, mode: ComposerMode) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.chat.console.mode = mode;
        mailbox.chat.console.auto_focus = false;
    }
    /// Chat Auto: the chat input took (or gave back) the keyboard.
    pub fn chat_auto_focus(&self, focused: bool) {
        lock(&self.mailbox).chat.console.auto_focus = focused;
    }
    pub fn chat_communication(
        &self,
        list: Option<CommunicationList>,
        name: &str,
        add: bool,
    ) -> bool {
        edit_lists(&mut lock(&self.mailbox), list, name, add)
    }
    pub fn chat_show_lists(&self) {
        show_lists(&mut lock(&self.mailbox));
    }
    #[cfg(bevy_shell)]
    pub fn chat_export_log(
        &self,
        scope: u64,
        tab: ConsoleTab,
        channel: Option<&oteryn_client_ui::chat::ChannelTab>,
        destination: Option<(std::path::PathBuf, bool)>,
    ) -> Option<bevy_tasks::Task<()>> {
        let snapshot = {
            let mut mailbox = lock(&self.mailbox);
            let panel = &mut mailbox.chat;
            if panel.scope != scope
                || panel.console.tab != tab
                || panel.console.current.as_ref() != channel
            {
                return None;
            }
            let snapshot = panel.clone();
            panel.feedback = Some("Saving channel log…".into());
            snapshot
        };
        let mailbox = self.mailbox.clone();
        let language = oteryn_client_ui::localization::current();
        Some(
            bevy_tasks::IoTaskPool::get_or_init(|| {
                bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
            })
            .spawn(async move {
                oteryn_client_ui::localization::with_language(language, || {
                    let result = (|| {
                        let (path, append) = match destination {
                            Some(destination) => destination,
                            None => {
                                let directory = crate::crash_report::user_data_directory()
                                    .ok_or_else(|| {
                                        std::io::Error::other(tr!(
                                            "Cannot locate the user configuration directory."
                                        ))
                                    })?;
                                std::fs::create_dir_all(&directory)?;
                                (directory.join("chat.log"), true)
                            }
                        };
                        write_log(&snapshot, &path, append)
                    })();
                    report_log_result(&mailbox, &result);
                });
            }),
        )
    }
    #[cfg(bevy_shell)]
    pub fn local_persistence_notice(&self, message: String) {
        lock(&self.mailbox).chat.feedback = Some(message);
    }
    pub fn chat_save_log(&self, path: &Path, append: bool) -> std::io::Result<()> {
        save_log(&self.mailbox, path, append)
    }
}
pub(in crate::play) fn select(mailbox: &mut Mailbox, tab: ConsoleTab) {
    mailbox.chat.console.select(tab);
}
pub(super) fn drop_tab(mailbox: &mut Mailbox, tab: ConsoleTab, x: i32, width: i32) -> bool {
    mailbox.chat.open && mailbox.chat.console.drop_tab(tab, x, width)
}
pub(in crate::play) fn toggle_filter(mailbox: &mut Mailbox) {
    mailbox.chat.console.show_messages = !mailbox.chat.console.show_messages;
}
pub(in crate::play) fn cycle_mode(mailbox: &mut Mailbox) {
    mailbox.chat.console.mode = mailbox.chat.console.mode.next();
    mailbox.chat.console.auto_focus = false;
}
pub(in crate::play) fn edit_lists(
    mailbox: &mut Mailbox,
    list: Option<CommunicationList>,
    name: &str,
    add: bool,
) -> bool {
    let changed = if let Some(list) = list {
        mailbox.chat.console.communication.edit(list, name, add)
    } else {
        [
            CommunicationList::Ignore,
            CommunicationList::Whitelist,
            CommunicationList::Blacklist,
        ]
        .into_iter()
        .all(|list| mailbox.chat.console.communication.edit(list, name, false))
    };
    if !changed {
        mailbox.chat.feedback =
            Some("Choose a valid player name; communication lists hold at most 200 names".into());
        return false;
    }
    mailbox.chat_private.communication = mailbox.chat.console.communication.clone();
    mailbox.chat_party_room.communication = mailbox.chat.console.communication.clone();
    show_lists(mailbox);
    true
}
/// Report the three communication lists in the chat feedback line.
pub(in crate::play) fn show_lists(mailbox: &mut Mailbox) {
    use oteryn_client_ui::localization::{Language, current};
    let pl = current() == Language::Pl;
    let prefs = &mailbox.chat.console.communication;
    let names = |set: &oteryn_client_ui::chat::NameList| {
        if set.is_empty() {
            return String::from("—");
        }
        set.iter().collect::<Vec<_>>().join(", ")
    };
    let labels = if pl {
        ["Ignorowani", "Biała lista", "Czarna lista"]
    } else {
        ["Ignored", "Whitelist", "Blacklist"]
    };
    mailbox.chat.feedback = Some(
        labels
            .into_iter()
            .zip([&prefs.ignored, &prefs.whitelist, &prefs.blacklist])
            .map(|(label, set)| format!("{label}  ·  {}", names(set)))
            .collect::<Vec<_>>()
            .join("\n"),
    );
}
pub(in crate::play) fn save_log(
    shared: &SharedMailbox,
    path: &Path,
    append: bool,
) -> std::io::Result<()> {
    let snapshot = lock(shared).chat.clone();
    let result = write_log(&snapshot, path, append);
    report_log_result(shared, &result);
    result
}

fn write_log(
    snapshot: &oteryn_client_ui::chat::ChatPanel,
    path: &Path,
    append: bool,
) -> std::io::Result<()> {
    let write = |file: &mut std::fs::File| oteryn_client_ui::chat::write_log(snapshot, file);
    if !append {
        #[cfg(windows)]
        return export_windows::replace(path, write);
        #[cfg(not(windows))]
        return replace_export(path, write);
    }
    #[cfg(windows)]
    let mut file = export_windows::open(path, true)?;
    #[cfg(not(windows))]
    let mut file = open_export(path, true)?;
    write(&mut file)
}

#[cfg(not(windows))]
fn replace_export(
    path: &Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let path = std::path::absolute(path)?;
    let parent = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temporary
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    write(temporary.as_file_mut())?;
    temporary.as_file().sync_all()?;
    match open_export(&path, false) {
        Ok(_validated) => temporary.persist(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            temporary.persist_noclobber(path)
        }
        Err(error) => return Err(error),
    }
    .map_err(|error| error.error)?;
    Ok(())
}

#[cfg(not(windows))]
fn open_export(path: &Path, append: bool) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(append).write(true).append(append);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let metadata = file.metadata()?;
        if !metadata.is_file()
            || metadata.uid() != rustix::process::geteuid().as_raw()
            || metadata.mode() & 0o077 != 0
        {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        if append {
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(file)
}

fn report_log_result(shared: &SharedMailbox, result: &std::io::Result<()>) {
    lock(shared).chat.feedback = Some(match result {
        Ok(()) => tr!("Channel log written").into(),
        Err(error) => lfmt!("Could not write channel log: {error}", error = error),
    });
}
use crate::play::Outbox;
use oteryn_client_ui::chat::{ConsoleDisplay, console_request};
impl PlayLink {
    pub fn console_display(&self, display: ConsoleDisplay) -> Result<(), &'static str> {
        if !display.valid() {
            return Err("Choose a supported console font size");
        }
        let mut mailbox = lock(&self.mailbox);
        mailbox.chat.console.display = display;
        self.refresh_console_levels(&mut mailbox, true);
        Ok(())
    }
    pub(in crate::play) fn refresh_console_levels(&self, mailbox: &mut Mailbox, force: bool) {
        let chat = &mut mailbox.chat;
        let payload = if force {
            console_request(chat)
        } else if chat.selected && chat.console.display.levels {
            chat.console.metadata.query_new_speakers(&chat.lines)
        } else {
            None
        };
        if let Some(payload) = payload
            && self
                .commands
                .send(PlayCommand::Feature(
                    oteryn_client_runtime::raw_feature::FeatureCommand {
                        capability: 7,
                        kind: 6117,
                        payload,
                    },
                ))
                .is_err()
            && let Some(names) = mailbox.chat.console.metadata.pending.take()
        {
            mailbox.chat.console.metadata.finish_query(&names, false);
        }
    }
}
/// Send what a channel command asks for; a closed session leaves a feedback line instead.
pub(in crate::play) fn channel_command(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    command: impl FnOnce(&mut Mailbox) -> Option<oteryn_session::ChatIntent>,
) {
    if let Some(intent) = command(mailbox)
        && commands.send(PlayCommand::ChatPublic(intent)).is_err()
    {
        mailbox.chat_public.pending = false;
        mailbox.chat_private.pending = false;
        mailbox.chat_private.pending_intent = None;
        mailbox.chat.console.focus = None;
        mailbox.chat.feedback = Some(tr!("The session has ended").into());
    }
}

fn dialog_entries(mailbox: &Mailbox) -> Vec<ChannelEntry> {
    oteryn_client_ui::chat::dialog_entries(
        mailbox.chat_private.list.as_ref(),
        mailbox.chat_public.rooms,
        oteryn_client_ui::chat_guild_room::available(&mailbox.chat),
        &mailbox.chat.console.guests.rooms,
        mailbox.chat_party_room.selected,
    )
}

fn open_channel_entry(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    entry: &ChannelEntry,
) -> bool {
    if *entry == ChannelEntry::Local(oteryn_client_ui::chat::ChannelTab::Guild) {
        return crate::play::feature_0036_chat_guild_room::input::open_locked(mailbox, commands);
    }
    if *entry == ChannelEntry::Party {
        if !mailbox.chat_party_room.selected {
            return false;
        }
        mailbox.chat_party_room.open = true;
        return true;
    }
    channel_command(mailbox, commands, |mailbox| {
        oteryn_client_ui::chat::open_entry(
            &mut mailbox.chat,
            &mut mailbox.chat_public,
            &mut mailbox.chat_private,
            entry,
        )
    });
    true
}

/// Confirm the channel list dialog: open the selected row, or the private-message tab of the
/// typed name. The native dialog calls this with the mailbox it already holds.
pub(in crate::play) fn dialog_confirm(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
) -> bool {
    use oteryn_client_ui::chat::DialogAction;
    let entries = dialog_entries(mailbox);
    match mailbox.chat.console.dialog.confirm(&entries) {
        Some(DialogAction::Entry(entry)) => open_channel_entry(mailbox, commands, &entry),
        Some(DialogAction::Conversation(name)) => {
            oteryn_client_ui::chat::open_conversation(&mut mailbox.chat, &name)
        }
        None => false,
    }
}

impl Mailbox {
    pub(in crate::play) fn console_events(&mut self, events: &[oteryn_session::SessionEvent]) {
        let received = crate::play::feature_0007_chat::view::clock::local_seconds();
        for event in events {
            match event {
                oteryn_session::SessionEvent::ChatLine(delta) => {
                    if let Some(text) =
                        oteryn_client_ui::analyser_charm_source::damage_line(&delta.value)
                    {
                        self.chat.console.push_notice(
                            oteryn_client_ui::chat::NoticeClass::Status,
                            text,
                            received,
                        );
                        // The retained log keeps the line, so its receipt is counted too.
                        self.chat.pending_lines = self.chat.pending_lines.wrapping_add(1);
                        self.chat.console.metadata.received(&delta.value, received);
                        continue;
                    }
                    #[cfg(bevy_shell)]
                    match &delta.value {
                        oteryn_session::ChatLine::System { text } => self.window_notice(
                            crate::play::feature_local_text_messages::view::NoticeKind::System,
                            text.clone(),
                        ),
                        oteryn_session::ChatLine::Private { speaker_name, text }
                            if !speaker_name
                                .eq_ignore_ascii_case(&self.party.own_character_name)
                                && self.chat.console.communication.visible(&delta.value) =>
                        {
                            self.window_notice(
                                crate::play::feature_local_text_messages::view::NoticeKind::Private,
                                format!("{speaker_name}: {text}"),
                            );
                        }
                        _ => {}
                    }
                    if let oteryn_session::ChatLine::Guild(line) = &delta.value {
                        oteryn_client_ui::chat_guild_guest::line_received(
                            &mut self.chat,
                            line.guild_id,
                        );
                    }
                    self.chat.pending_lines = self.chat.pending_lines.wrapping_add(1);
                    self.chat
                        .console
                        .receive_line(&delta.value, &self.party.own_character_name);
                    self.chat.console.metadata.received(&delta.value, received);
                }
                oteryn_session::SessionEvent::ServerMessage(delta) => {
                    use oteryn_client_ui::chat::NoticeClass;
                    let (class, text) = match &delta.value {
                        oteryn_session::ServerMessage::Advance(text) => {
                            (NoticeClass::Event, text.clone())
                        }
                        oteryn_session::ServerMessage::StatusText(text) => {
                            // OTClient's `displayMessage`: loot has its own tab, and the
                            // Server Log only while that tab is closed.
                            use crate::play::feature_local_text_messages::view as loot;
                            let further = std::mem::take(&mut self.chat.console.loot_continues);
                            let class = if further || loot::loot_report(text).is_some() {
                                self.chat.console.loot_continues = loot::loot_continues(text);
                                NoticeClass::Loot
                            } else {
                                NoticeClass::Status
                            };
                            #[cfg(bevy_shell)]
                            let text = loot::localized_loot(text).unwrap_or_else(|| {
                                if further {
                                    loot::localized_loot_items(text)
                                } else {
                                    text.clone()
                                }
                            });
                            #[cfg(not(bevy_shell))]
                            let text = text.clone();
                            (class, text)
                        }
                        oteryn_session::ServerMessage::Warning(text) => {
                            (NoticeClass::Warning, format!("Warning: {text}"))
                        }
                        oteryn_session::ServerMessage::BossDefeated(creature) => (
                            NoticeClass::Event,
                            oteryn_client_ui::boss_defeated::defeat_text(creature),
                        ),
                        oteryn_session::ServerMessage::LeaderMonsterKilled { .. } => continue,
                        oteryn_session::ServerMessage::PartyLoot(loot) => {
                            // As in OTClient, the loot option hides the screen label only.
                            self.chat.console.push_party_loot(&loot.text, received);
                            continue;
                        }
                    };
                    self.chat.console.push_notice(class, &text, received);
                }
                oteryn_session::SessionEvent::Presentation(delta) => {
                    for event in &delta.value {
                        if let Some((class, text)) = self.combat_line(event.kind) {
                            self.chat.console.push_notice(class, &text, received);
                        }
                    }
                }
                oteryn_session::SessionEvent::ChatSnapshot(_) => {
                    #[cfg(bevy_shell)]
                    self.window_notices.retain(|notice| notice.kind != crate::play::feature_local_text_messages::view::NoticeKind::Private);
                    self.chat.scope = self.chat.scope.wrapping_add(1);
                    self.chat.console.metadata.reset_history();
                    self.chat.console.reset_extensions();
                    self.published.chat = None;
                }
                _ => {}
            }
        }
        self.chat
            .console
            .judge_arrivals(&self.party.own_character_name);
    }
}

impl Outbox {
    pub(in crate::play) fn console_result(&self, result: &oteryn_session::GatedCommandResult) {
        let mut mailbox = lock(&self.0);
        let Some(names) = mailbox.chat.console.metadata.pending.take() else {
            return;
        };
        let accepted = matches!(
            result.status,
            oteryn_session::CommandStatus::Accepted
                | oteryn_session::CommandStatus::DuplicateReplay
        );
        let levels = accepted
            .then(|| oteryn_client_runtime::chat::console::decode_levels(&result.payload))
            .flatten()
            .filter(|levels| levels.len() == names.len());
        mailbox
            .chat
            .console
            .metadata
            .finish_query(&names, levels.is_some());
        let Some(levels) = levels else {
            mailbox.chat.feedback = Some(
                if accepted {
                    "Invalid speaker level reply"
                } else {
                    "The server refused the speaker level request"
                }
                .into(),
            );
            return;
        };
        for (name, level) in names.into_iter().zip(levels) {
            if let Some(level) = level {
                mailbox.chat.console.metadata.levels.insert(name, level);
            } else {
                mailbox.chat.console.metadata.levels.remove(&name);
            }
        }
    }
}

/// Cache the complete captions; ownership can change a label without adding a tab.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn update_tab_labels(held: &mut Vec<String>, labels: &[String]) -> bool {
    if held == labels {
        return false;
    }
    held.clear();
    held.extend_from_slice(labels);
    true
}

/// Called by the native window procedure, including nonqueued activation messages.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn native_activation(input: &mut crate::play::PreferenceInput, active: bool) {
    if !active {
        let _ = input.route_chat(
            &crate::play::ReferencePreferences::default(),
            &[oteryn_input_actions::NormalizedInputEvent::FocusChanged { focused: false }],
            true,
        );
    }
}

/// Native editors use the same saved custom bindings as the game window.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn native_key(
    link: &PlayLink,
    input: &mut crate::play::PreferenceInput,
    virtual_key: u32,
    modifiers: oteryn_input_actions::Modifiers,
    pressed: bool,
    repeat: bool,
    extended: bool,
) -> bool {
    use oteryn_input_actions::{ButtonState, KeyCode, NormalizedInputEvent};
    let code = match virtual_key {
        0x41..=0x5a => virtual_key - 0x41 + 4,
        0x31..=0x39 => virtual_key - 0x31 + 30,
        0x30 => 39,
        0x70..=0x7b => virtual_key - 0x70 + 58,
        0x0d if extended => 88,
        0x0d => 40,
        0x1b => 41,
        0x25 => 80,
        0x26 => 82,
        0x27 => 79,
        0x28 => 81,
        0x61 => 89,
        0x63 => 91,
        0x67 => 95,
        0x69 => 97,
        // With Num Lock off these keypad keys report navigation virtual keys.
        0x23 if !extended => 89,
        0x22 if !extended => 91,
        0x24 if !extended => 95,
        0x21 if !extended => 97,
        0x09 => 43,
        0x20 => 44,
        _ => return false,
    };
    let Ok(code) = KeyCode::new(code as u16) else {
        return false;
    };
    let mut preferences = lock(&link.mailbox).local_preferences.clone();
    // The native editor handles text and editing itself. Only session utility bindings
    // are dispatched here; settings-only actions belong to the game/settings thread.
    preferences.custom_hotkeys.retain(|_, action| {
        matches!(
            action,
            crate::play::CustomAction::Utility {
                action: crate::play::UtilityAction::CloseCurrentChannel
                    | crate::play::UtilityAction::NextChannel
                    | crate::play::UtilityAction::PreviousChannel
                    | crate::play::UtilityAction::OpenChannelList
                    | crate::play::UtilityAction::OpenHelpChannel
                    | crate::play::UtilityAction::ToggleLensHelp
            }
        )
    });
    preferences.action_keys.0.clear();
    let bound = preferences.custom_hotkeys.keys().any(|chord| {
        crate::play::feature_local_reference_preferences::settings::parse_action_chord(chord)
            == Some((code, modifiers))
    });
    let event = NormalizedInputEvent::Key {
        code,
        modifiers,
        repeat,
        state: if pressed {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    };
    let Ok(routed) = input.route_chat(&preferences, &[event], true) else {
        return false;
    };
    let actions = input.take_custom_actions();
    for action in &actions {
        if let crate::play::CustomAction::Utility { action } = action {
            link.utility_action(*action);
        }
    }
    (bound && routed.is_empty()) || !actions.is_empty()
}

#[cfg(any(test, feature = "test-support", windows))]
#[path = "export_policy.rs"]
mod export_policy;

#[cfg(windows)]
#[path = "export_windows.rs"]
mod export_windows;
