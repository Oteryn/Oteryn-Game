//! Numerical Item and Wheel contributions from the same fenced cast snapshot.

pub fn world_event_leech(runtime: &crate::foundation::ChannelRuntimeV1) -> (u16, u16) {
    if runtime.world_event_leech_active(
        oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::unix_ms_now(),
    ) {
        (300, 100)
    } else {
        (0, 0)
    }
}
