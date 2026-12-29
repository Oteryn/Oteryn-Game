//! Guild actions addressed by character name (capability 801).
use super::GuildPanel;
use oteryn_client_runtime::guild::ChatDisposition;

/// The longest character or guild name a guild request can carry.
const MAX_CHARACTER_NAME_BYTES: usize = 29;

/// Whether a guild request can carry the name; what the name may be stays the server's decision.
pub(super) fn fits_request(name: &str) -> bool {
    name.len() <= MAX_CHARACTER_NAME_BYTES && !name.contains('\0')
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
