use crate::play::{Outbox, Pushed, mailbox::lock};
use oteryn_session::{AppliedDelta, world_clock::WorldClock};
pub(in crate::play) fn clock(pushed: &mut Pushed, delta: AppliedDelta<WorldClock>) {
    oteryn_client_ui::world_light::protocol::apply(&mut pushed.world_clock, delta.value);
}
/// The clock of a snapshot, at the login or when the server replaces it.
pub(in crate::play) fn decoded(payload: &[u8]) -> Option<WorldClock> {
    oteryn_client_runtime::world_light::decode_world_clock(payload).ok()
}
impl Outbox {
    pub(in crate::play) fn world_light_initialize(&self, payload: Option<Vec<u8>>) {
        lock(&self.0).pushed.world_clock = payload.and_then(|bytes| decoded(&bytes));
    }
}
