//! Current NPC identity, conversation and range shared by Bank and Premium services.
use super::*;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::service_context::{
    LiveNpc, Position, live_npc,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::service_context::{
    npc_in_talk_range, speaker_position,
};

pub fn at_placement(
    runtime: &ChannelRuntimeV1,
    observer: ExactActorRef,
    session: GameSessionId,
    named: EntityRef,
    (x, y, floor): (u16, u16, i8),
) -> bool {
    // Placements use native -z and live cells use runtime z.
    live_npc(runtime, observer, session, named)
        .and_then(|npc| runtime.npc_placement(npc.actor))
        .is_some_and(|placement| {
            (placement.x, placement.y, placement.floor)
                == (i32::from(x), i32::from(y), -i16::from(floor))
        })
}
