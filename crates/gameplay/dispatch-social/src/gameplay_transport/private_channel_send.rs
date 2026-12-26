use super::{ChatDisposition, ChatIntentResult, ChatText, GameSessionId, result};
use crate::chat::relay::RelayDestination;
use crate::durability::private_channel::Publication;
use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::ChatRuntime;

pub(super) fn seal(
    chat: &ChatRuntime,
    session: GameSessionId,
    publication: &Publication,
    text: ChatText,
) -> Result<(String, String), ChatIntentResult> {
    // A private room uses neither the shared spam bucket nor its mute.
    if !chat.knows(session) {
        return Err(result(ChatDisposition::ChatUnavailable));
    }
    chat.relay()
        .ok_or(result(ChatDisposition::ChatUnavailable))?
        .seal_line(
            RelayDestination::PrivateChannel {
                channel_id: publication.channel_id,
                epoch: publication.epoch,
            },
            publication.sender_name.clone(),
            text,
        )
        .map_err(result)
}
