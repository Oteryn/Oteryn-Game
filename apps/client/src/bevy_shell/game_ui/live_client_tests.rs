//! Test-only: the whole client on a real session, with the test as the server.
pub(in crate::bevy_shell) mod batch17_script;
mod batch7_exchange;
use super::hud::wire_tests;
use crate::{
    bevy_shell::{
        click_harness::{Client, TestResult},
        owner::{ActivePlay, HostOwner},
    },
    play::{PlayView, play_channel, run_session},
};
pub(in crate::bevy_shell) use batch7_exchange::texts;
use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
    },
    prelude::*,
    window::PrimaryWindow,
};
use oteryn_session::test_support::wire::{
    self, CommandStatus, DomainSnapshot, world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{DuplexStream, ReadHalf, WriteHalf},
    runtime::Runtime,
    sync::Mutex,
};

pub(in crate::bevy_shell) mod batch23_answers;

mod batch16_requests;
mod batch27_crash_report;
pub(in crate::bevy_shell) mod batch33_window;
pub(in crate::bevy_shell) mod batch36_layout;
pub(in crate::bevy_shell) mod layout;

/// The server probes an idle link at this pace (FND04B-LIVENESS-IDLE-PROBE-MS). The client
/// ends a session whose server is silent for 20 seconds.
const PROBE: Duration = Duration::from_secs(5);

/// The server's end of one admitted session.
pub(in crate::bevy_shell) struct Server {
    runtime: Runtime,
    peer: ReadHalf<DuplexStream>,
    /// Shared with the task that probes the link.
    frames: Arc<Mutex<WriteHalf<DuplexStream>>>,
    /// Deltas and command results share one server sequence.
    sequence: u64,
}

impl Server {
    /// Admits "Knight" at (100, 100, 7) beside "Ally", with these capabilities and domains.
    pub fn admit(
        capabilities: &[u32],
        domains: &[DomainSnapshot<'_>],
    ) -> TestResult<(ActivePlay, Self)> {
        Self::admit_as("", capabilities, domains)
    }

    /// The same with the UUID of the selected character; an empty one is unknown to the client.
    pub fn admit_as(
        character: &str,
        capabilities: &[u32],
        domains: &[DomainSnapshot<'_>],
    ) -> TestResult<(ActivePlay, Self)> {
        // The join always sends the creatures, which only this capability allows.
        let mut selected = capabilities.to_vec();
        selected.push(CAPABILITY_WORLD_SPATIAL_ENTITIES);
        selected.sort_unstable();
        selected.dedup();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_stack_size(64 << 20)
            .enable_all()
            .build()?;
        let (session, peer) = runtime.block_on(wire_tests::admit(&selected, domains))?;
        let mut view = PlayView::from_join(session.join_snapshot())?.with_join_scene(&session)?;
        view.use_shared_frontend();
        let (link, commands, outbox) = play_channel();
        link.use_shared_frontend();
        if !character.is_empty() {
            link.world_channels(character, "", &[]);
        }
        runtime.spawn(run_session(session, commands, outbox));
        let (peer, frames) = tokio::io::split(peer);
        let frames = Arc::new(Mutex::new(frames));
        let probes = Arc::clone(&frames);
        runtime.spawn(async move {
            for probe in 1.. {
                tokio::time::sleep(PROBE).await;
                let Ok(frame) = wire::encode_liveness_probe(1, probe) else {
                    return;
                };
                let mut frames = probes.lock().await;
                if oteryn_session::write_frame(&mut *frames, &frame)
                    .await
                    .is_err()
                {
                    return;
                }
            }
        });
        let server = Self {
            runtime,
            peer,
            frames,
            sequence: 0,
        };
        Ok((ActivePlay { view, link }, server))
    }

    /// Sends an encoded frame as it is.
    pub fn write(&mut self, frame: &[u8]) -> TestResult {
        self.runtime.block_on(async {
            let mut frames = self.frames.lock().await;
            oteryn_session::write_frame(&mut *frames, frame).await
        })?;
        Ok(())
    }

    /// Sends the delta that takes `domain` from revision `base` to the next one.
    pub fn push(&mut self, domain: u32, base: u64, kind: u32, payload: &[u8]) -> TestResult {
        self.sequence += 1;
        let frame =
            wire::encode_state_delta(1, self.sequence, domain, base, base + 1, kind, payload)?;
        self.write(&frame)
    }

    /// The next command the client sends must be exactly this one; its answers to the probes
    /// are no commands.
    pub fn command(&mut self, id: u64, kind: u32, payload: &[u8]) -> TestResult {
        self.runtime
            .block_on(wire_tests::command(&mut self.peer, id, kind, payload))
    }

    /// Accepts the command.
    pub fn accept(&mut self, id: u64, payload: &[u8]) -> TestResult {
        self.sequence += 1;
        let frame =
            wire::encode_command_result(1, self.sequence, id, CommandStatus::Accepted, payload)?;
        self.write(&frame)
    }
}

/// The client in the game on an admitted session.
pub(in crate::bevy_shell) struct Live {
    pub client: Client,
    pub server: Server,
}

impl Live {
    pub fn new(
        size: [u32; 2],
        capabilities: &[u32],
        domains: &[DomainSnapshot<'_>],
    ) -> TestResult<Self> {
        let (play, server) = Server::admit(capabilities, domains)?;
        let client = Client::new(size, |owner, _| {
            owner.play = Some(play);
            // Each speaker's level is a question of its own; a test about levels turns them on.
            owner.settings.preferences.console.levels = false;
            Ok(())
        })?;
        Ok(Self { client, server })
    }

    /// The option that opens a tab for each private message; it is off as in OTClient.
    pub fn private_tabs(&mut self) {
        let mut owner = self.client.app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.preferences.console.auto_private_tabs = true;
        self.client.app.update();
    }

    /// The played session as the client holds it.
    pub fn play(app: &App) -> Option<&ActivePlay> {
        app.world().non_send::<HostOwner>().play.as_ref()
    }

    /// One key change as the window backend reports it, then one frame.
    pub fn key(&mut self, key_code: KeyCode, logical_key: Key, state: ButtonState) -> TestResult {
        let world = self.client.app.world_mut();
        let window = world
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(world)?;
        let text = match (&logical_key, state) {
            (Key::Character(text), ButtonState::Pressed) => Some(text.clone()),
            (Key::Space, ButtonState::Pressed) => Some(" ".into()),
            _ => None,
        };
        world.write_message(KeyboardInput {
            key_code,
            logical_key,
            state,
            text,
            repeat: false,
            window,
        });
        self.client.app.update();
        Ok(())
    }

    /// Presses and releases one key.
    pub fn tap(&mut self, key_code: KeyCode, logical_key: Key) -> TestResult {
        self.key(key_code, logical_key.clone(), ButtonState::Pressed)?;
        self.key(key_code, logical_key, ButtonState::Released)
    }
}
