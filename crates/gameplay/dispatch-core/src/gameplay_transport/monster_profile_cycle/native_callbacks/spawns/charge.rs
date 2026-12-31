use super::{ChannelRuntimeV1, QualifiedNativeEntryRoom, emit_speech};
use crate::foundation::ExactActorRef;
use oteryn_gameplay_encounters::bosses::source_callbacks::callback_speech::CallbackSpeech;

pub(super) fn in_sight(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> Result<bool, ()> {
    let at = runtime
        .read_actor_position(actor)
        .map_err(|_| ())?
        .position();
    Ok(runtime
        .committed_player_positions()
        .into_iter()
        .any(|player| {
            at.floor == player.floor && crate::ai_think::targeting::sees_native(at, player)
        }))
}

pub(super) fn warn(
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    actor: ExactActorRef,
) {
    if let Ok(warning) = CallbackSpeech::generator_warning(runtime, actor) {
        emit_speech(room, vec![warning]);
    }
}
