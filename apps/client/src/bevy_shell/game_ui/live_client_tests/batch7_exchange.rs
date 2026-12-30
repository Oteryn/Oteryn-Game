//! One exchange of a window with the server: the next command, its answer and what the window
//! then shows.
use super::{CommandStatus, Live, Server, wire};
use crate::bevy_shell::click_harness::TestResult;
use bevy::prelude::*;
use std::time::{Duration, Instant};

const DEADLINE: Duration = Duration::from_secs(5);
/// How long one look at the link lasts before the client draws its next frame.
const LOOK: Duration = Duration::from_millis(5);

/// Every text below the node, one per line.
pub(in crate::bevy_shell) fn texts(world: &World, root: Entity) -> String {
    let mut lines = Vec::new();
    let mut open = vec![root];
    while let Some(entity) = open.pop() {
        if let Some(text) = world.get::<Text>(entity) {
            lines.push(text.0.as_str());
        }
        if let Some(children) = world.get::<Children>(entity) {
            // The last one goes in first, so that the texts come from the top.
            open.extend(children.iter().rev());
        }
    }
    lines.join("\n")
}

/// Every text of the client, for a failure message.
fn all_texts(app: &mut App) -> String {
    let world = app.world_mut();
    let lines: Vec<&str> = world
        .query::<&Text>()
        .iter(world)
        .map(|text| text.0.as_str())
        .collect();
    lines.join("\n")
}

impl Live {
    /// The number and the payload of the next command, which must be of this kind. The client
    /// draws frames while the server waits. A command sent twice is met here as well: its copy
    /// is the next command instead of the expected one.
    pub fn request(&mut self, kind: u32) -> TestResult<(u64, Vec<u8>)> {
        let Self { client, server } = self;
        let Server { runtime, peer, .. } = server;
        let mut next = Box::pin(async {
            loop {
                let frame = oteryn_session::read_frame(peer).await?;
                let message = wire::decode_wire_envelope(&frame)?.message_type();
                if message != wire::MessageType::LivenessAck {
                    return Ok::<_, oteryn_session::SessionError>(frame);
                }
            }
        });
        let end = Instant::now() + DEADLINE;
        let frame = loop {
            let look = runtime.block_on(async { tokio::time::timeout(LOOK, &mut next).await });
            if let Ok(frame) = look {
                break frame.map_err(|error| {
                    format!(
                        "the link ended before command {kind}: {error}; the client shows\n{}",
                        all_texts(&mut client.app)
                    )
                })?;
            }
            if Instant::now() >= end {
                return Err(format!(
                    "no command {kind} reached the server; the client shows\n{}",
                    all_texts(&mut client.app)
                )
                .into());
            }
            client.app.update();
        };
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        if command.command_type != kind {
            return Err(format!(
                "command {} with {} bytes came instead of {kind}; the client shows\n{}",
                command.command_type,
                command.payload.len(),
                all_texts(&mut client.app)
            )
            .into());
        }
        Ok((command.command_id, command.payload.to_vec()))
    }

    /// Answers the command with this status.
    pub fn reply(&mut self, id: u64, status: CommandStatus, payload: &[u8]) -> TestResult {
        self.server.sequence += 1;
        let frame = wire::encode_command_result(1, self.server.sequence, id, status, payload)?;
        self.server.write(&frame)
    }

    /// Waits until a text below the window's root has this part. The chat repeats some notices,
    /// so a text elsewhere does not count.
    pub fn reads(&mut self, part: &str, root: impl Fn(&mut App) -> Option<Entity>) -> TestResult {
        let shown = |app: &mut App| root(app).map(|root| texts(app.world(), root));
        let read = self.client.wait(part, |app| {
            shown(app).is_some_and(|text| text.contains(part))
        });
        read.map_err(|error| {
            let text = shown(&mut self.client.app).unwrap_or_else(|| "no window".to_owned());
            format!("{error}; the window shows\n{text}").into()
        })
    }
}
