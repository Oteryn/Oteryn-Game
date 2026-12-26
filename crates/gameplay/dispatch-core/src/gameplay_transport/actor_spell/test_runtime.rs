//! A Channel runtime with one player, for the tests of this crate and of the features.
use crate::foundation::{
    ChannelContentPin, ChannelId, ChannelRuntimeV1, ExactActorRef, GameSessionId, NodeId, WorldId,
};

const fn uuid_v7(tag: u8) -> [u8; 16] {
    [
        0x01, 0x90, 0x00, 0x00, 0x00, tag, 0x70, 0x00, 0x80, 0x00, 0, 0, 0, 0, 0, tag,
    ]
}

/// A Channel runtime with one committed player actor bound to the session `tag`.
pub fn runtime_with_player(tag: u8) -> (ChannelRuntimeV1, ExactActorRef, GameSessionId) {
    runtime_with_capacity(tag, 2)
}

// Source multi-child fixtures use the SAME existing committed-assignment owner with enough
// physical slots; legacy two-slot tests keep their original capacity. No production grant.
pub fn runtime_with_capacity(
    tag: u8,
    capacity: usize,
) -> (ChannelRuntimeV1, ExactActorRef, GameSessionId) {
    let world = WorldId::decode(&uuid_v7(0x60)).expect("world");
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid_v7(0x61)).expect("channel"),
        NodeId::decode(&uuid_v7(0x62)).expect("node"),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        capacity,
        ChannelContentPin::test(world),
    )
    .expect("channel runtime");
    let session = GameSessionId::decode(&uuid_v7(tag)).expect("session");
    let reservation = runtime.reserve_fresh_session(session).expect("reserve");
    let actor = runtime.commit_fresh_session(reservation).expect("commit");
    (runtime, actor, session)
}
