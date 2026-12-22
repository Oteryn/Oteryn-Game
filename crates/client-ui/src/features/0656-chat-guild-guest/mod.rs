//! Guild chats this session was invited to as a guest (capability 656). Each invited room is a
//! channel tab named after its guild; the server alone decides who may read and speak there.
use crate::chat::{ChannelTab, ChatPanel, Console};
use oteryn_client_runtime::chat_guild_room::GuildRoomState;
pub use oteryn_client_runtime::chat_guild_room::{GUILD_GUEST_RANK, GuestRoom};
use std::time::{Duration, Instant};

/// A refused room list is read again after this delay, at most this many times in a row.
const RETRY_DELAY: Duration = Duration::from_secs(5);
const MAX_RETRIES: u8 = 3;

/// The guest side of the chat console.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuestChats {
    pub selected: bool,
    pub rooms: Vec<GuestRoom>,
    /// The room list has no push: it is read again when something hints that it changed.
    pub refresh_due: bool,
    retry_at: Option<Instant>,
    retries: u8,
    /// The guild of the line being received, if it is neither the own guild nor a listed room.
    pub(crate) unlisted: Option<[u8; 16]>,
}

impl GuestChats {
    pub fn refresh(&mut self) {
        self.refresh_due = self.selected;
        self.retries = 0;
    }

    /// Whether to read the room list now: something hinted at a change, or a retry is due.
    pub fn take_refresh(&mut self, now: Instant) -> bool {
        let due = self.selected && (self.refresh_due || self.retry_at.is_some_and(|at| at <= now));
        if due {
            self.refresh_due = false;
            self.retry_at = None;
        }
        due
    }
}

/// A guild line outside the own guild and the listed rooms means a new invitation.
pub fn line_received(panel: &mut ChatPanel, guild: [u8; 16]) {
    let foreign = match &panel.guild {
        GuildRoomState::Member { guild_id, .. } => *guild_id != guild,
        GuildRoomState::Absent => true,
        GuildRoomState::Unavailable => false,
    };
    let unlisted = foreign && room(&panel.console, guild).is_none();
    panel.console.guests.unlisted = unlisted.then_some(guild);
    if unlisted {
        panel.console.guests.refresh();
    }
}

/// The tabs of the invited rooms for the channel list, in the server's order.
#[must_use]
pub fn tabs(rooms: &[GuestRoom]) -> Vec<ChannelTab> {
    rooms
        .iter()
        .map(|room| ChannelTab::GuildGuest(room.guild))
        .collect()
}

/// The invited room of a guild, if the server listed one.
#[must_use]
pub fn room(console: &Console, guild: [u8; 16]) -> Option<&GuestRoom> {
    console.guests.rooms.iter().find(|room| room.guild == guild)
}

/// The reply to a room list read. A refusal, such as a busy guild, says nothing about the
/// invitations: the known rooms stay and the list is read again a little later.
pub fn rooms_result(console: &mut Console, rooms: Option<Vec<GuestRoom>>, now: Instant) {
    if let Some(rooms) = rooms {
        console.guests.retries = 0;
        replace_rooms(console, rooms);
    } else if console.guests.retries < MAX_RETRIES {
        console.guests.retries += 1;
        console.guests.retry_at = Some(now + RETRY_DELAY);
    }
}

/// The server's room list replaces the previous one; a tab whose invitation ended closes. The
/// selected tab stays until the player leaves it, so its draft never reaches another channel.
pub fn replace_rooms(console: &mut Console, rooms: Vec<GuestRoom>) {
    console.guests.rooms = rooms;
    let gone: Vec<ChannelTab> = console
        .channels
        .iter()
        .filter(|tab| {
            matches!(tab, ChannelTab::GuildGuest(guild) if room(console, *guild).is_none())
                && console.current.as_ref() != Some(*tab)
        })
        .cloned()
        .collect();
    for tab in &gone {
        console.drop_channel(tab);
    }
}

/// A member hears the guild in its own channel, so a room listed before joining closes. A player
/// who has it selected moves to that channel: a draft for the guild stays with the guild.
pub fn close_own_guild(panel: &mut ChatPanel) {
    let GuildRoomState::Member { guild_id, .. } = &panel.guild else {
        return;
    };
    let own = ChannelTab::GuildGuest(*guild_id);
    let mut rooms = std::mem::take(&mut panel.console.guests.rooms);
    rooms.retain(|room| ChannelTab::GuildGuest(room.guild) != own);
    replace_rooms(&mut panel.console, rooms);
    if panel.console.current == Some(own) && crate::chat_guild_room::available(panel) {
        panel.guild_open = true;
        panel.console.open_channel(ChannelTab::Guild);
        crate::chat_guild_room::show_motd_notice(panel);
    }
}

/// Closes a guest tab the player just left if its invitation has ended.
pub(crate) fn left_channel(console: &mut Console, left: Option<ChannelTab>) {
    if let Some(ChannelTab::GuildGuest(guild)) = left
        && room(console, guild).is_none()
    {
        let tab = ChannelTab::GuildGuest(guild);
        if console.current.as_ref() != Some(&tab) {
            console.drop_channel(&tab);
        }
    }
}

/// The server's text rule: at most 1,020 bytes as received, no control characters and 1 to 255
/// characters once trimmed.
fn sendable(text: &str) -> bool {
    let trimmed = text.trim();
    text.len() <= 1_020
        && !text.chars().any(char::is_control)
        && !trimmed.is_empty()
        && trimmed.chars().count() <= 255
}

/// A guest's lines carry the guest rank in every guild chat they are heard in.
#[must_use]
pub fn speaker(name: &str, rank: u8) -> String {
    if rank == GUILD_GUEST_RANK {
        lfmt!("{} (guest)", name)
    } else {
        name.to_owned()
    }
}

/// The guild and text to send while a guest room is selected. `None` leaves the composer to the
/// other destinations; `Some(None)` consumed a message that cannot be sent.
pub fn request(panel: &mut ChatPanel) -> Option<Option<([u8; 16], String)>> {
    let Some(ChannelTab::GuildGuest(guild)) = panel.console.current else {
        return None;
    };
    if crate::chat::inline_text(&panel.text) {
        return None;
    }
    if room(&panel.console, guild).is_none() {
        panel.feedback = Some(tr!("You are not invited to this channel").into());
        return Some(None);
    }
    if !panel.selected || panel.pending || !panel.console.can_send() {
        panel.feedback = Some(tr!("Chat unavailable or waiting for the server").into());
        return Some(None);
    }
    if !sendable(&panel.text) {
        panel.feedback = Some(tr!("Enter one line of 1 to 255 characters").into());
        return Some(None);
    }
    panel.pending = true;
    panel.feedback = None;
    Some(Some((guild, panel.text.clone())))
}

#[cfg(test)]
mod tests;
