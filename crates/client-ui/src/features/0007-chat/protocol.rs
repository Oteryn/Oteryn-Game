use super::display::speaker;
use super::{ChatPanel, Mode};
use oteryn_client_runtime::chat::{ChatIntent, ChatSpeechMode};
use oteryn_client_runtime::chat_public_channels::ChatRoom;
pub fn request(panel: &mut ChatPanel, mode: Mode, recipient: &str) -> Option<ChatIntent> {
    if !panel.selected || panel.pending || !panel.console.can_send() {
        panel.feedback = Some(tr!("Chat unavailable or waiting for the server").into());
        return None;
    }
    if panel.text.trim().is_empty() || panel.text.len() > 1_020 || panel.text.contains('\0') {
        panel.feedback = Some(tr!("Enter a message of at most 1,020 bytes").into());
        return None;
    }
    if let Some(intent) = inline_request(panel) {
        return intent;
    }
    let intent = if mode == Mode::Guild {
        return crate::chat_guild_room::request(panel);
    } else if mode == Mode::Private {
        let name = recipient.trim();
        if name.is_empty() || name.len() > 120 || name.contains('\0') {
            panel.feedback = Some(tr!("Enter a player name of at most 120 bytes").into());
            return None;
        }
        ChatIntent::Private {
            recipient_name: name.into(),
            text: panel.text.clone(),
        }
    } else {
        ChatIntent::Say {
            mode: speech(mode),
            text: panel.text.clone(),
        }
    };
    panel.pending = true;
    panel.feedback = None;
    Some(intent)
}

fn speech(voice: Mode) -> ChatSpeechMode {
    match voice {
        Mode::Whisper => ChatSpeechMode::Whisper,
        Mode::Yell => ChatSpeechMode::Yell,
        _ => ChatSpeechMode::Say,
    }
}

/// Send the composer text to the selected channel tab; `None` while a fixed tab is selected.
/// The voice is for a tab that takes no text of its own.
pub fn channel_request(panel: &mut ChatPanel, voice: Mode) -> Option<ChatIntent> {
    use super::ChannelTab;
    if panel.selected
        && !panel.pending
        && panel.console.can_send()
        && let Some(intent) = inline_request(panel)
    {
        return intent;
    }
    let channel = panel.console.current.clone()?;
    if !panel.selected || panel.pending || !panel.console.can_send() {
        panel.feedback = Some(tr!("Chat unavailable or waiting for the server").into());
        return None;
    }
    if panel.text.trim().is_empty() || panel.text.len() > 1_020 || panel.text.contains('\0') {
        panel.feedback = Some(tr!("Enter a message of at most 1,020 bytes").into());
        return None;
    }
    let text = panel.text.clone();
    let intent = match channel {
        // Receive-only tabs redirect typed text to local chat, as the Global client does.
        ChannelTab::Loot | ChannelTab::ServerLog | ChannelTab::Npc => ChatIntent::Say {
            mode: speech(voice),
            text,
        },
        ChannelTab::Guild => return crate::chat_guild_room::request(panel),
        // Guest speech is no `ChatIntent`: `chat_guild_guest::request` takes it first.
        ChannelTab::GuildGuest(_) => return None,
        ChannelTab::Room(room) => ChatIntent::Room { room, text },
        ChannelTab::Private(channel_id) => ChatIntent::PrivateChannel(
            oteryn_client_runtime::chat_private_channel::PrivateChannelIntent::Say {
                channel_id,
                text,
            },
        ),
        ChannelTab::Conversation(recipient_name) => ChatIntent::Private {
            recipient_name,
            text,
        },
    };
    panel.pending = true;
    panel.feedback = None;
    Some(intent)
}

fn inline_speech(text: &str) -> Option<ChatSpeechMode> {
    [
        ("#w ", ChatSpeechMode::Whisper),
        ("#y ", ChatSpeechMode::Yell),
        ("#s ", ChatSpeechMode::Say),
    ]
    .into_iter()
    .find(|(prefix, _)| {
        text.get(..3)
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    })
    .map(|(_, mode)| mode)
}

/// Whether the text names its own destination instead of the selected channel.
pub fn inline_text(text: &str) -> bool {
    inline_speech(text).is_some() || text.starts_with(['*', '@'])
}

// Inline commands take precedence over the selected destination, including auto-sent hotkeys.
fn inline_request(panel: &mut ChatPanel) -> Option<Option<ChatIntent>> {
    let original = panel.text.as_str();
    let speech = inline_speech(original);
    let mut retained = String::new();
    let intent = if let Some(mode) = speech {
        ChatIntent::Say {
            mode,
            text: original[3..].trim_start().into(),
        }
    } else if let Some(delimiter @ ('*' | '@')) = original.chars().next() {
        let Some((name, message)) = original[1..].split_once(delimiter) else {
            panel.feedback = Some("Close the private-message recipient delimiter".into());
            return Some(None);
        };
        let name = name.trim();
        if name.is_empty() || name.len() > 120 || name.contains('\0') {
            panel.feedback = Some("Enter a player name of at most 120 bytes".into());
            return Some(None);
        }
        if delimiter == '*' {
            retained = format!("*{name}* ");
        }
        ChatIntent::Private {
            recipient_name: name.into(),
            text: message.trim_start().into(),
        }
    } else {
        return None;
    };
    let text = match &intent {
        ChatIntent::Say { text, .. } | ChatIntent::Private { text, .. } => text,
        _ => return Some(None),
    };
    if text.trim().is_empty() || text.len() > 1020 || text.contains('\0') {
        panel.feedback = Some("Enter a message of at most 1,020 bytes".into());
        return Some(None);
    }
    panel.text = retained;
    panel.pending = true;
    panel.feedback = None;
    Some(Some(intent))
}

type Private = crate::chat_private_channel::ChatPanel;

fn room_request(
    chat: &ChatPanel,
    public: &mut ChatPanel,
    intent: crate::chat_public_channels::Intent,
    room: ChatRoom,
) -> Option<ChatIntent> {
    let selected = public.selected;
    public.selected = chat.selected && (selected || !room.requires_public_channels());
    let command = crate::chat_public_channels::request(public, intent);
    public.selected = selected;
    command
}

fn open_room(chat: &mut ChatPanel, public: &mut ChatPanel, room: ChatRoom) -> Option<ChatIntent> {
    use super::{ChannelTab, PendingFocus};
    use crate::chat_public_channels::Intent;
    let tab = ChannelTab::Room(room);
    if public.rooms.contains(room) {
        chat.console.open_channel(tab);
        return None;
    }
    let command = room_request(chat, public, Intent::Open(room), room);
    if command.is_some() {
        chat.console.focus = Some(PendingFocus::Tab(tab));
        chat.console.await_channel();
    } else {
        chat.feedback = public.feedback.clone();
    }
    command
}

/// OpenHelpChannel: select the Help tab, asking the server to open the room first if needed.
pub fn open_help(chat: &mut ChatPanel, public: &mut ChatPanel) -> Option<ChatIntent> {
    open_room(chat, public, ChatRoom::Help)
}

/// Open the channel a channel-list row names. Private-channel tabs open once the server
/// accepted the join (see [`private_result`]).
pub fn open_entry(
    chat: &mut ChatPanel,
    public: &mut ChatPanel,
    private: &mut Private,
    entry: &super::ChannelEntry,
) -> Option<ChatIntent> {
    use super::{ChannelEntry, PendingFocus};
    use crate::chat_private_channel::{Intent, request};
    let (id, intent) = match entry {
        ChannelEntry::Room(room) => return open_room(chat, public, *room),
        ChannelEntry::Party => return None, // The play controller owns the Party Chat window.
        ChannelEntry::Local(tab) => {
            chat.console.open_channel(tab.clone());
            return None;
        }
        ChannelEntry::CreateOwn => (None, Intent::Create),
        ChannelEntry::Own(id) | ChannelEntry::Invitation { channel_id: id, .. } => {
            (Some(*id), Intent::Join)
        }
    };
    if id.is_some() {
        private.channel = id;
    }
    let command = request(private, intent).map(ChatIntent::PrivateChannel);
    if command.is_none() {
        chat.feedback = private.feedback.clone();
        return None;
    }
    chat.console.await_channel();
    if id.is_none() {
        chat.console.focus = Some(PendingFocus::OwnChannel);
    }
    command
}

/// Open a private-message tab. The name is the recipient of its lines; no wire call is needed.
pub fn open_conversation(chat: &mut ChatPanel, name: &str) -> bool {
    let name = name.trim();
    if name.is_empty() || name.len() > 120 || name.contains('\0') {
        chat.feedback = Some(tr!("Enter a player name of at most 120 bytes").into());
        return false;
    }
    chat.console
        .open_channel(super::ChannelTab::Conversation(name.into()));
    true
}

pub fn close_room(
    chat: &mut ChatPanel,
    public: &mut ChatPanel,
    room: ChatRoom,
) -> Option<ChatIntent> {
    let command = room_request(
        chat,
        public,
        crate::chat_public_channels::Intent::Close(room),
        room,
    );
    if command.is_none() {
        chat.feedback = public.feedback.clone();
    }
    command
}

/// CloseCurrentChannel: leave or close the selected channel tab. Fixed tabs stay.
pub fn close_current(
    chat: &mut ChatPanel,
    public: &mut ChatPanel,
    private: &mut Private,
) -> Option<ChatIntent> {
    let tab = chat.console.current.clone()?;
    close_channel(chat, public, private, tab)
}

/// Leave or close one channel tab, selected or not.
pub fn close_channel(
    chat: &mut ChatPanel,
    public: &mut ChatPanel,
    private: &mut Private,
    tab: super::ChannelTab,
) -> Option<ChatIntent> {
    use super::ChannelTab;
    match tab {
        ChannelTab::Room(room) => {
            // The tab disappears when the server reports the room closed.
            close_room(chat, public, room)
        }
        ChannelTab::Private(id) => {
            private.channel = Some(id);
            let command = crate::chat_private_channel::request(
                private,
                crate::chat_private_channel::Intent::Leave,
            )
            .map(ChatIntent::PrivateChannel);
            if command.is_none() {
                chat.feedback = private.feedback.clone();
            }
            command
        }
        ChannelTab::Guild => {
            chat.console.drop_channel(&tab);
            chat.guild_open = false;
            chat.guild_motd_notice = None;
            None
        }
        ChannelTab::Conversation(_)
        | ChannelTab::GuildGuest(_)
        | ChannelTab::Loot
        | ChannelTab::ServerLog
        | ChannelTab::Npc => {
            chat.console.drop_channel(&tab);
            None
        }
    }
}

/// The server's answer to a private-channel command: an accepted join opens (and selects)
/// the tab, an accepted leave closes it, a refusal forgets a pending own-channel focus.
pub fn private_result(
    chat: &mut ChatPanel,
    intent: Option<crate::chat_private_channel::Intent>,
    channel: Option<u16>,
    outcome: &oteryn_client_runtime::chat_private_channel::ChatOutcome,
) {
    use super::ChannelTab;
    use crate::chat_private_channel::Intent;
    use oteryn_client_runtime::chat_private_channel::ChatDisposition;
    if outcome.disposition != ChatDisposition::Ok {
        chat.console.forget_awaited();
        return;
    }
    match (intent, channel) {
        (Some(Intent::Join), Some(id)) => {
            chat.console.channel_confirmed(ChannelTab::Private(id));
        }
        (Some(Intent::Leave), Some(id)) => chat.console.drop_channel(&ChannelTab::Private(id)),
        _ => {}
    }
}

pub fn console_request(panel: &mut super::ChatPanel) -> Option<Vec<u8>> {
    if !panel.selected || !panel.console.display.levels || panel.console.metadata.pending.is_some()
    {
        return None;
    }
    let mut names = Vec::new();
    for line in panel.lines.iter().rev() {
        if let Some(name) = speaker(line)
            && !names.iter().any(|n| n == name)
        {
            names.push(name.to_owned());
        }
    }
    if names.is_empty() {
        return None;
    }
    // Rotate through the bounded retained log, including senders above the visible tail.
    let start = panel.console.metadata.next_names % names.len();
    let names: Vec<String> = names
        .iter()
        .cycle()
        .skip(start)
        .take(names.len().min(32))
        .cloned()
        .collect();
    panel.console.metadata.next_names = start + names.len();
    panel.console.metadata.begin_query(names)
}
