use super::ChatPartyRoomPanel;
use oteryn_client_runtime::chat_public_channels::{ChatDisposition, ChatIntent, ChatOutcome};

pub fn request(panel: &mut ChatPartyRoomPanel) -> Option<ChatIntent> {
    if !panel.selected {
        panel.feedback = Some(tr!("Party chat is unavailable in this session").into());
        return None;
    }
    if panel.pending {
        panel.feedback = Some(tr!("Waiting for the server").into());
        return None;
    }
    if panel.text.is_empty() || panel.text.len() > 1_020 {
        panel.feedback = Some(tr!("Enter a message of at most 1,020 bytes").into());
        return None;
    }
    panel.pending = true;
    panel.feedback = None;
    Some(ChatIntent::Party {
        text: panel.text.clone(),
    })
}

pub fn apply_result(panel: &mut ChatPartyRoomPanel, outcome: &ChatOutcome) {
    panel.pending = false;
    panel.feedback = match outcome.disposition {
        ChatDisposition::Ok => None,
        ChatDisposition::Muted | ChatDisposition::Exhausted => Some(lfmt!(
            "Wait {} seconds before speaking",
            outcome.wait_seconds
        )),
        ChatDisposition::LevelTooLow => Some(tr!("Your level is too low").into()),
        ChatDisposition::NoVocation => Some(tr!("This room requires a vocation").into()),
        ChatDisposition::RoomNotOpen => Some(tr!("Open the room before speaking").into()),
        ChatDisposition::ChatUnavailable => Some(tr!("Chat is unavailable").into()),
        ChatDisposition::NotOnline => Some(tr!("The named player is not online").into()),
        ChatDisposition::Rejected => Some(tr!("The server rejected the chat command").into()),
        ChatDisposition::NotAllowed => Some(tr!("You are not allowed in this room").into()),
        ChatDisposition::NotInvited => Some(tr!("You are not invited to this channel").into()),
    };
}

pub fn replace_rooms(
    panel: &mut ChatPartyRoomPanel,
    rooms: oteryn_client_runtime::cl25a_protocol::ChatRoomSet,
) {
    panel.rooms = rooms;
}
pub fn push_line(
    panel: &mut ChatPartyRoomPanel,
    line: oteryn_client_runtime::cl25a_protocol::ChatLine,
) {
    if !matches!(
        line,
        oteryn_client_runtime::cl25a_protocol::ChatLine::Party { .. }
    ) {
        return;
    }
    panel.lines.push(line);
    if panel.lines.len() > 100 {
        panel.lines.remove(0);
    }
}
