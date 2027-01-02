//! The guilds and players whose identifiers the session has already read, offered by name where a
//! request takes only an identifier. No request finds either by a name.
use crate::play::PlayLink;

/// The identifier as the forms take it.
pub(super) fn hex(id: &[u8]) -> String {
    id.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The guilds that invited the player and those whose chat the player may read as a guest.
pub(super) fn known_guilds(link: &PlayLink) -> Vec<([u8; 16], String)> {
    let invitations = link.guild_panel().invitations;
    let rooms = link.chat_panel().console.guests.rooms;
    by_name(
        invitations
            .into_iter()
            .map(|guild| (guild.guild, guild.name))
            .chain(rooms.into_iter().map(|guild| (guild.guild, guild.name))),
    )
}

/// The members of the own guild and the players on the Exiva list.
pub(super) fn known_players(link: &PlayLink) -> Vec<([u8; 16], String)> {
    let listed = link.exiva_panel().list;
    by_name(
        link.guild_panel()
            .roster
            .into_iter()
            .map(|member| (member.character, member.name))
            .chain(listed.into_iter().flat_map(|list| list.players)),
    )
}

fn by_name(known: impl Iterator<Item = ([u8; 16], String)>) -> Vec<([u8; 16], String)> {
    let mut known: Vec<_> = known.collect();
    known.sort_by(|a, b| (&a.1, a.0).cmp(&(&b.1, b.0)));
    known.dedup();
    known
}
