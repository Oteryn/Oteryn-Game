//! Guild chats this session was invited to as a guest (capability 656). Each invited room is a
//! channel tab named after its guild; the server alone decides who may read and speak there.
use crate::chat::{ChannelTab, ChatPanel, Console};
use oteryn_client_runtime::chat_guild_room::GuildRoomState;
pub use oteryn_client_runtime::chat_guild_room::{GUILD_GUEST_RANK, GuestRoom};

/// The guest side of the chat console.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuestChats {
    pub selected: bool,
    pub rooms: Vec<GuestRoom>,
    /// The room list has no push: it is read again when something hints that it changed.
    pub refresh_due: bool,
}

impl GuestChats {
    pub fn refresh(&mut self) {
        self.refresh_due = self.selected;
    }
}

/// A guild line outside the own guild and the listed rooms means a new invitation.
pub fn line_received(panel: &mut ChatPanel, guild: [u8; 16]) {
    let foreign = match &panel.guild {
        GuildRoomState::Member { guild_id, .. } => *guild_id != guild,
        GuildRoomState::Absent => true,
        GuildRoomState::Unavailable => false,
    };
    if foreign && room(&panel.console, guild).is_none() {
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

/// A member hears the guild in its own channel, so a room listed before joining closes.
pub fn close_own_guild(panel: &mut ChatPanel) {
    let GuildRoomState::Member { guild_id, .. } = &panel.guild else {
        return;
    };
    if room(&panel.console, *guild_id).is_some() {
        let mut rooms = std::mem::take(&mut panel.console.guests.rooms);
        rooms.retain(|room| room.guild != *guild_id);
        replace_rooms(&mut panel.console, rooms);
    }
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
    if panel.text.trim().is_empty() || panel.text.len() > 1_020 || panel.text.contains('\0') {
        panel.feedback = Some(tr!("Enter a message of at most 1,020 bytes").into());
        return Some(None);
    }
    panel.pending = true;
    panel.feedback = None;
    Some(Some((guild, panel.text.clone())))
}

#[cfg(test)]
mod tests;
