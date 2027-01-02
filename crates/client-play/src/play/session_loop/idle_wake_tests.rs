//! An idle session sends what the player asked for without sitting out its wait.
use super::{
    lane01_marks_tests::{Error, scenario},
    run_session,
};
use crate::play::{
    mailbox::{
        Mailbox,
        logout::{
            ExchangeCommand, ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection,
            ExchangeRequest,
        },
    },
    play_channel,
    tests::tests_audit::wire_admission,
};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{StepDirection, read_frame};
use std::time::Duration;

#[derive(Debug, Default)]
struct Projection(Option<ExchangeId>);

impl ExchangeProjection for Projection {
    fn reserve(&mut self, _: &mut Mailbox, id: ExchangeId) -> bool {
        self.0 = Some(id);
        true
    }

    fn current(&self, _: &Mailbox, id: ExchangeId) -> bool {
        self.0 == Some(id)
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn resolved(&mut self, _: &mut Mailbox, _: ExchangeId, _: ExchangeOutcome, _: bool) {}
}

/// Asks in the middle of an idle wait. The clock is paused, so it only moves while the session
/// waits: a request that leaves at once leaves in no time at all.
fn leaves_at_once(ask: impl FnOnce(&crate::play::PlayLink) + Send + 'static) -> Result<(), Error> {
    scenario(async move {
        let selected = [6, wire::logout::CAPABILITY_LOGOUT_V1];
        let (session, mut peer) = wire_admission(1, &selected, None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        tokio::time::sleep(Duration::from_millis(47)).await;
        let asked = tokio::time::Instant::now();
        ask(&link);
        let frame = read_frame(&mut peer).await?;
        assert_eq!(asked.elapsed(), Duration::ZERO);
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_id, 7);
        drop(peer);
        task.await?;
        Ok(())
    })
}

#[test]
fn an_idle_session_sends_a_queued_command_at_once() -> Result<(), Error> {
    leaves_at_once(crate::play::PlayLink::request_logout)
}

#[test]
fn an_idle_session_sends_a_registered_exchange_at_once() -> Result<(), Error> {
    leaves_at_once(|link| {
        let request = ExchangeRequest {
            kind: ExchangeKind::Read,
            command: ExchangeCommand::Step {
                direction: StepDirection::East,
                not_before: None,
            },
            stamp: None,
            recovery: None,
            projection: Box::<Projection>::default(),
        };
        assert!(link.register_exchange(request).is_some());
    })
}
