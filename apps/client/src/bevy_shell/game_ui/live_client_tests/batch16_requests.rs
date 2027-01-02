//! The client's next request whatever its number, a refusal of it, and what a window says.
use super::{Live, Server};
use crate::bevy_shell::{
    click_harness::{Client, TestResult},
    ui::toolbar::grid::ControlButton,
};
use bevy::prelude::*;
use oteryn_session::{
    SessionError,
    test_support::wire::{self, CommandStatus, DomainSnapshot, MessageType},
};
use std::time::{Duration, Instant};

/// How long the client may take to ask.
const DEADLINE: Duration = Duration::from_secs(5);
/// How long the test listens between two frames of the client.
const PAUSE: Duration = Duration::from_millis(5);

impl Server {
    /// Refuses the command.
    pub fn refuse(&mut self, id: u64, payload: &[u8]) -> TestResult {
        self.sequence += 1;
        let frame =
            wire::encode_command_result(1, self.sequence, id, CommandStatus::Rejected, payload)?;
        self.write(&frame)
    }
}

/// The open windows do not ask by themselves, so a test sees only what a click sends.
pub(super) fn quiet_windows(app: &mut App) {
    app.insert_resource(crate::bevy_shell::game_ui::task_tracker::OpenReads(false));
}

impl Live {
    /// Joins with this button as the only one of the toolbar's grid and clicks it. The Store
    /// button stands beside the grid.
    pub fn opened_by(
        size: [u32; 2],
        button: &'static str,
        capabilities: &[u32],
        domains: &[DomainSnapshot<'_>],
    ) -> TestResult<Self> {
        let (play, server) = Server::admit(capabilities, domains)?;
        let mut client = Client::new(size, |owner, _| {
            owner.play = Some(play);
            owner.settings.preferences.toolbar_order =
                (button != "store").then(|| vec![button.into()]);
            Ok(())
        })?;
        quiet_windows(&mut client.app);
        client.click(button, |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &ControlButton)>()
                .iter(world)
                .find_map(|(entity, control)| {
                    let wanted = match control {
                        ControlButton::Grid(control) => control.id() == button,
                        ControlButton::Store => button == "store",
                        _ => false,
                    };
                    wanted.then_some(entity)
                })
        })?;
        Ok(Self { client, server })
    }

    /// Runs frames until the client's next command has arrived; it must be of this kind.
    pub fn asks(&mut self, what: &str, kind: u32) -> TestResult<(u64, Vec<u8>)> {
        let Self { client, server } = self;
        let Server { runtime, peer, .. } = server;
        // One read goes on over all the frames, so no byte of a command is lost.
        let mut arrival = Box::pin(async {
            loop {
                let frame = oteryn_session::read_frame(peer).await?;
                let message = wire::decode_wire_envelope(&frame)?.message_type();
                if message != MessageType::LivenessAck {
                    return Ok::<_, SessionError>(frame);
                }
            }
        });
        let end = Instant::now() + DEADLINE;
        let frame = loop {
            client.app.update();
            let arrived = runtime.block_on(async {
                let arrived = tokio::time::timeout(PAUSE, &mut arrival);
                arrived.await
            });
            if let Ok(frame) = arrived {
                break frame.map_err(|error| format!("{what}: {error:?}"))?;
            }
            if Instant::now() >= end {
                return Err(
                    format!("no request for {what}; the client shows {}", said(client)).into(),
                );
            }
        };
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        if command.command_type != kind {
            return Err(format!("{what}: {kind} expected, not {command:?}").into());
        }
        Ok((command.command_id, command.payload.to_vec()))
    }

    /// The client's next command must be this one; returns its number.
    pub fn asks_for(&mut self, what: &str, kind: u32, payload: &[u8]) -> TestResult<u64> {
        let (id, asked) = self.asks(what, kind)?;
        assert_eq!(asked, payload, "{what}");
        Ok(id)
    }

    /// Waits until a laid out text has this part.
    pub fn shows(&mut self, part: &str) -> TestResult {
        self.client
            .wait(part, |app| {
                texts(app).iter().any(|text| text.contains(part))
            })
            .map_err(|error| format!("{error}; the client shows {}", said(&mut self.client)).into())
    }

    /// Whether a laid out text has this part now.
    pub fn says(&mut self, part: &str) -> bool {
        texts(&mut self.client.app)
            .iter()
            .any(|text| text.contains(part))
    }
}

/// The texts with a size that nothing hides; they may need scrolling to.
fn texts(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    world
        .query::<(&Text, &ComputedNode, &InheritedVisibility)>()
        .iter(world)
        .filter(|(_, node, visibility)| visibility.get() && node.size().cmpgt(Vec2::ZERO).all())
        .map(|(text, ..)| text.0.clone())
        .collect()
}

fn said(client: &mut Client) -> String {
    texts(&mut client.app).join(" | ")
}
