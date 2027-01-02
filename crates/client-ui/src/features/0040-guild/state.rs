//! Guild actions addressed by character name (capability 801).
use super::{GuildCommand, GuildPanel, Intent};
use oteryn_client_runtime::guild::ChatDisposition;

/// The longest character or guild name a guild request can carry.
const MAX_CHARACTER_NAME_BYTES: usize = 29;

/// Whether a guild request can carry the name; what the name may be stays the server's decision.
fn fits_request(name: &str) -> bool {
    name.len() <= MAX_CHARACTER_NAME_BYTES && !name.contains('\0')
}

/// The most ranks a guild has, and so the highest rank level a request can carry.
const MAX_RANKS: u8 = 20;

/// A value the codec cannot carry must not reach it: its error ends the session.
pub(super) fn refuse_unsendable(panel: &mut GuildPanel, intent: &Intent) -> bool {
    let refusal: String = match intent {
        Intent::Found(name) if !fits_request(name) => "Enter a valid guild name".into(),
        Intent::Invite(name) if !fits_request(name) => tr!("Enter a valid character name").into(),
        Intent::SetRank { level, .. } if !(1..=MAX_RANKS).contains(level) => {
            tr!("Enter a member row and a rank level").into()
        }
        _ => return false,
    };
    panel.feedback = Some(refusal);
    true
}

/// The character an action by name is for. An action that cannot be sent says why.
pub(super) fn named_character(panel: &mut GuildPanel, name: &str) -> Option<String> {
    let name = name.trim();
    let refusal = if !panel.by_name {
        tr!("This guild action is unavailable in this session")
    } else if panel.own.is_none() {
        tr!("You are not in a guild")
    } else if name.is_empty()
        || name.len() > MAX_CHARACTER_NAME_BYTES
        || name.chars().any(char::is_control)
    {
        tr!("Enter a valid character name")
    } else {
        return Some(name.to_owned());
    };
    panel.feedback = Some(refusal.into());
    None
}

pub(super) fn guest_edit_feedback(disposition: ChatDisposition) -> &'static str {
    match disposition {
        ChatDisposition::Ok => tr!("Guild action accepted"),
        // The server gives this one answer for a missing rank and for a name it cannot use.
        ChatDisposition::NotAllowed => tr!(
            "The guild chat guests did not change. Check your guild rank, the name and whether that player is online."
        ),
        ChatDisposition::ChatUnavailable => tr!("Chat is unavailable"),
        _ => tr!("Guild request refused by the server"),
    }
}

/// The message of the guild as the guild window sends it. A text that cannot be sent says why.
pub fn request_window_message(panel: &mut GuildPanel, text: &str) -> Option<GuildCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    let text = text.trim();
    let refusal = match &panel.own {
        None => tr!("You are not in a guild"),
        Some(own) if own.own_rank != 1 => tr!("Only the guild leader can set the guild message"),
        Some(own) => match super::request_message(own, text) {
            Ok(command) => {
                panel.pending = true;
                panel.messaging = true;
                panel.feedback = None;
                return Some(command);
            }
            Err(_) => tr!("The guild message is longer than 255 bytes"),
        },
    };
    panel.feedback = Some(refusal.into());
    None
}

/// The server's answer to a guild change as the window reads it.
pub(super) fn guild_intent_feedback(code: u8) -> &'static str {
    // The server sends the durable GuildResult code plus one, with 14 for an invalid name.
    match code {
        1 => tr!("Guild action accepted"),
        2 => tr!("You cannot perform this guild action"),
        3 => tr!("You are already in a guild"),
        4 => tr!("The guild is full"),
        5 => tr!("You have not been invited to this guild"),
        6 => tr!("The guild has reached its invitation limit"),
        7 => tr!("The guild is disbanding"),
        8 => tr!("The guild deadline has passed"),
        9 => tr!("That guild name is already taken"),
        10 => tr!("This account already holds a guild position"),
        11 => tr!("Premium Time is required for this guild action"),
        12 => tr!("Characters on the starter island cannot hold this guild position"),
        13 => tr!("The guild has changed. Refresh and try again"),
        14 => tr!("Enter a valid guild name"),
        _ => tr!("Invalid guild reply"),
    }
}
