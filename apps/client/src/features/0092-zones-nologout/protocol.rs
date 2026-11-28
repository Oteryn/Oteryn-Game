use crate::play::Pushed;
use oteryn_session::{AppliedDelta, ServerNotification};

pub(in crate::play) fn message(pushed: &mut Pushed, delta: AppliedDelta<ServerNotification>) {
    pushed.server_messages.push(delta);
}
