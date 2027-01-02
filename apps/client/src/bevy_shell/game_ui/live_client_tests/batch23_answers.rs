//! A real session whose server answers every command by a rule, while the player clicks.
use super::{Live, Server};
use crate::bevy_shell::{
    click_harness::{Client, TestResult},
    ui::toolbar::grid::ControlButton,
};
use bevy::prelude::*;
use oteryn_session::test_support::wire::{self, CommandStatus, DomainSnapshot};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use tokio::runtime::Runtime;

/// Longer than two of the client's own five-second refreshes.
const DEADLINE: Duration = Duration::from_secs(15);

type Log = Arc<Mutex<Vec<(u32, Vec<u8>)>>>;

/// The client on a session that is answered in the background.
pub(in crate::bevy_shell) struct Answered {
    pub client: Client,
    /// Every command the client sent: its type and its exact bytes.
    log: Log,
    _runtime: Runtime,
}

/// The client in the game on an admitted session, with this one button in the toolbar grid.
pub(in crate::bevy_shell) fn join(
    size: [u32; 2],
    capabilities: &[u32],
    domains: &[DomainSnapshot<'_>],
    button: &str,
) -> TestResult<Live> {
    let (play, server) = Server::admit(capabilities, domains)?;
    let mut client = Client::new(size, |owner, _| {
        owner.play = Some(play);
        owner.settings.preferences.toolbar_order = Some(vec![button.into()]);
        Ok(())
    })?;
    super::batch16_requests::quiet_windows(&mut client.app);
    Ok(Live { client, server })
}

/// The control button of this id.
pub(in crate::bevy_shell) fn toolbar(app: &mut App, id: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &ControlButton)>()
        .iter(world)
        .find_map(|(entity, button)| {
            let found = match button {
                ControlButton::Grid(control) => control.id(),
                ControlButton::Extra(extra) => extra.id(),
                _ => return None,
            };
            (found == id).then_some(entity)
        })
}

/// The laid-out text that satisfies the rule.
pub(in crate::bevy_shell) fn text_where(
    app: &mut App,
    rule: impl Fn(&str) -> bool,
) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Text, &ComputedNode, &InheritedVisibility)>()
        .iter(world)
        .find_map(|(entity, text, node, visibility)| {
            (rule(&text.0) && visibility.get() && node.size().cmpgt(Vec2::ZERO).all())
                .then_some(entity)
        })
}

impl Live {
    /// Answers each command from now on: `Some` accepts it with this payload, `None` rejects it.
    pub fn answered(
        self,
        mut answer: impl FnMut(u32, &[u8]) -> Option<Vec<u8>> + Send + 'static,
    ) -> Answered {
        let Self { client, server } = self;
        let Server {
            runtime,
            mut peer,
            frames,
            mut sequence,
        } = server;
        let log = Log::default();
        let sent = Arc::clone(&log);
        runtime.spawn(async move {
            // The task ends with the session: the client closed it or sent no valid command.
            while let Ok(frame) = oteryn_session::read_frame(&mut peer).await {
                let Ok(envelope) = wire::decode_wire_envelope(&frame) else {
                    return;
                };
                if envelope.message_type() == wire::MessageType::LivenessAck {
                    continue;
                }
                let Ok(command) = envelope.client_command(1) else {
                    return;
                };
                sent.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((command.command_type, command.payload.to_vec()));
                let (status, payload) = match answer(command.command_type, command.payload) {
                    Some(payload) => (CommandStatus::Accepted, payload),
                    None => (CommandStatus::Rejected, Vec::new()),
                };
                sequence += 1;
                let Ok(reply) =
                    wire::encode_command_result(1, sequence, command.command_id, status, &payload)
                else {
                    return;
                };
                let mut frames = frames.lock().await;
                if oteryn_session::write_frame(&mut *frames, &reply)
                    .await
                    .is_err()
                {
                    return;
                }
            }
        });
        Answered {
            client,
            log,
            _runtime: runtime,
        }
    }
}

impl Answered {
    /// The payloads of the commands of this type, in the order the client sent them.
    pub fn sent(&self, kind: u32) -> Vec<Vec<u8>> {
        let log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        log.iter()
            .filter(|(sent, _)| *sent == kind)
            .map(|(_, payload)| payload.clone())
            .collect()
    }

    /// Runs frames until the client reaches the state, over the client's own refreshes too.
    pub fn until(&mut self, what: &str, mut ready: impl FnMut(&mut App) -> bool) -> TestResult {
        let end = Instant::now() + DEADLINE;
        loop {
            self.client.app.update();
            if Live::play(&self.client.app).is_none() {
                return Err(format!("the session ended before {what}").into());
            }
            if ready(&mut self.client.app) {
                return Ok(());
            }
            if Instant::now() >= end {
                let log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
                return Err(format!("{what} did not happen after {log:?}").into());
            }
            std::thread::yield_now();
        }
    }
}
