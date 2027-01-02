//! Sends the next registered stash request to the test server and settles its answer.
use super::*;

pub(super) async fn dispatch_registered_stash(
    incoming: &mut tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    outbox: &crate::play::Outbox,
    peer: &mut Peer,
) -> Result<StashResponse, Error> {
    use crate::combat_input::PlayCommand;
    let PlayCommand::RegisteredExchange { epoch, serial } = incoming.try_recv()? else {
        return Err("stash did not queue an exchange marker".into());
    };
    let mut attempt = outbox
        .take_ordered_exchange(epoch, serial)
        .ok_or("stash marker did not dispatch")?;
    loop {
        let reply = crate::play::session_loop::registered_exchange(peer, &attempt).await;
        outbox.hold_registered_reply(attempt.id, reply)?;
        outbox.stash_publish(peer);
        let (ended, next) = outbox.publish_exchange_reply_and_next(attempt.id);
        assert!(!ended);
        let Some(next) = next else { break };
        attempt = next;
    }
    Ok(crate::play::mailbox::lock(&outbox.0)
        .stash_fixture_response
        .take()
        .ok_or("stash did not settle a response")?)
}
