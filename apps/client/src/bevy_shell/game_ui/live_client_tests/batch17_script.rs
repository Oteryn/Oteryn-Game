//! Test-only: the whole client on a real session whose server answers every command by a script,
//! for windows that ask on their own at a pace the test does not know.
use super::Server;
use crate::bevy_shell::{
    click_harness::{Client, TestResult, options_page::named, player_keys::button_captioned},
    ui::toolbar::grid::ControlButton,
};
use bevy::prelude::*;
use oteryn_session::test_support::wire::{self, CommandStatus, DomainSnapshot};
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicU64, Ordering},
};
use tokio::{
    io::{DuplexStream, ReadHalf, WriteHalf},
    runtime::Runtime,
};

/// A state change the server sends, after the result of the command that made it.
struct Change {
    domain: u32,
    base: u64,
    kind: u32,
    payload: Vec<u8>,
}

/// What the server does with one command.
pub(in crate::bevy_shell) struct Answer {
    change: Option<Change>,
    status: CommandStatus,
    payload: Vec<u8>,
}

impl Answer {
    pub fn accept(payload: Vec<u8>) -> Self {
        Self {
            change: None,
            status: CommandStatus::Accepted,
            payload,
        }
    }

    pub fn reject(payload: Vec<u8>) -> Self {
        Self {
            status: CommandStatus::Rejected,
            ..Self::accept(payload)
        }
    }

    /// Accepts, then takes `domain` from revision `base` to the next one.
    pub fn change(domain: u32, base: u64, kind: u32, payload: Vec<u8>) -> Self {
        Self {
            change: Some(Change {
                domain,
                base,
                kind,
                payload,
            }),
            ..Self::accept(Vec::new())
        }
    }
}

/// The answer to a command of this type with this payload.
type Script = Box<dyn FnMut(u32, &[u8]) -> Result<Answer, String> + Send>;

/// The server's error as the script reports it.
pub(in crate::bevy_shell) fn fault(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// A client command: type, payload and whether the test has looked at it.
struct Heard {
    kind: u32,
    payload: Vec<u8>,
    taken: bool,
}

#[derive(Default)]
struct Log {
    heard: Vec<Heard>,
    faults: Vec<String>,
}

type Frames = Arc<tokio::sync::Mutex<WriteHalf<DuplexStream>>>;

/// The server's writing side; deltas and results share one sequence, counted under the lock.
#[derive(Clone)]
struct Voice {
    frames: Frames,
    sequence: Arc<AtomicU64>,
}

impl Voice {
    async fn send(
        &self,
        change: Option<&Change>,
        result: Option<(u64, &Answer)>,
    ) -> Result<(), String> {
        let mut frames = self.frames.lock().await;
        let next = || self.sequence.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some((id, answer)) = result {
            let frame = wire::encode_command_result(1, next(), id, answer.status, &answer.payload)
                .map_err(fault)?;
            oteryn_session::write_frame(&mut *frames, &frame)
                .await
                .map_err(fault)?;
        }
        if let Some(change) = change {
            let frame = wire::encode_state_delta(
                1,
                next(),
                change.domain,
                change.base,
                change.base + 1,
                change.kind,
                &change.payload,
            )
            .map_err(fault)?;
            oteryn_session::write_frame(&mut *frames, &frame)
                .await
                .map_err(fault)?;
        }
        Ok(())
    }
}

fn lock(log: &Mutex<Log>) -> MutexGuard<'_, Log> {
    log.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The command in this frame, or none for the client's answer to a probe.
fn command(frame: &[u8]) -> Result<Option<(u64, u32, Vec<u8>)>, String> {
    let envelope = wire::decode_wire_envelope(frame).map_err(fault)?;
    if envelope.message_type() == wire::MessageType::LivenessAck {
        return Ok(None);
    }
    let command = envelope.client_command(1).map_err(fault)?;
    Ok(Some((
        command.command_id,
        command.command_type,
        command.payload.to_vec(),
    )))
}

/// Answers every command until the session ends. A fault of the script is kept for the test's
/// failure message, and the command is refused.
async fn serve(
    mut peer: ReadHalf<DuplexStream>,
    voice: Voice,
    log: Arc<Mutex<Log>>,
    mut script: Script,
) {
    loop {
        let frame = match oteryn_session::read_frame(&mut peer).await {
            Ok(frame) => frame,
            Err(error) => {
                lock(&log)
                    .faults
                    .push(format!("the session ended: {error:?}"));
                return;
            }
        };
        let (id, kind, payload) = match command(&frame) {
            Ok(Some(command)) => command,
            Ok(None) => continue,
            Err(error) => {
                lock(&log).faults.push(error);
                continue;
            }
        };
        let answer = script(kind, &payload).unwrap_or_else(|error| {
            lock(&log).faults.push(format!("command {kind}: {error}"));
            Answer::reject(Vec::new())
        });
        lock(&log).heard.push(Heard {
            kind,
            payload,
            taken: false,
        });
        let sent = voice
            .send(answer.change.as_ref(), Some((id, &answer)))
            .await;
        if let Err(error) = sent {
            lock(&log).faults.push(format!("answer to {kind}: {error}"));
        }
    }
}

/// The client in the game on an admitted session with a scripted server.
pub(in crate::bevy_shell) struct Played {
    pub client: Client,
    runtime: Runtime,
    voice: Voice,
    log: Arc<Mutex<Log>>,
}

impl Played {
    pub fn new(
        size: [u32; 2],
        capabilities: &[u32],
        domains: &[DomainSnapshot<'_>],
        script: impl FnMut(u32, &[u8]) -> Result<Answer, String> + Send + 'static,
    ) -> TestResult<Self> {
        let (play, server) = Server::admit(capabilities, domains)?;
        let Server {
            runtime,
            peer,
            frames,
            sequence,
        } = server;
        let voice = Voice {
            frames,
            sequence: Arc::new(AtomicU64::new(sequence)),
        };
        let log = Arc::default();
        runtime.spawn(serve(
            peer,
            voice.clone(),
            Arc::clone(&log),
            Box::new(script),
        ));
        // The client asks on its own from its first frame and ends a session that leaves a command
        // unanswered for five seconds, so the server must answer while the client still starts.
        let client = Client::new(size, |owner, _| {
            owner.play = Some(play);
            Ok(())
        })?;
        Ok(Self {
            client,
            runtime,
            voice,
            log,
        })
    }

    /// The commands and faults so far, for a failure message.
    fn told(&self) -> String {
        let log = lock(&self.log);
        let heard: Vec<_> = log
            .heard
            .iter()
            .map(|heard| (heard.kind, &heard.payload))
            .collect();
        format!("commands {heard:?}, faults {:?}", log.faults)
    }

    fn explain<T>(&self, result: TestResult<T>) -> TestResult<T> {
        result.map_err(|error| format!("{error}; {}", self.told()).into())
    }

    /// Runs frames until the client reaches the state.
    pub fn wait(&mut self, what: &str, ready: impl FnMut(&mut App) -> bool) -> TestResult {
        let waited = self.client.wait(what, ready);
        self.explain(waited)
    }

    /// Sends the delta that takes `domain` from revision `base` to the next one.
    pub fn push(&mut self, domain: u32, base: u64, kind: u32, payload: Vec<u8>) -> TestResult {
        let change = Change {
            domain,
            base,
            kind,
            payload,
        };
        self.runtime
            .block_on(self.voice.send(Some(&change), None))?;
        Ok(())
    }

    /// The payload of the next command of this type the test has not looked at yet.
    pub fn sent(&mut self, kind: u32) -> TestResult<Vec<u8>> {
        let log = Arc::clone(&self.log);
        let mut found = None;
        let waited = self.client.wait(&format!("command {kind}"), |_| {
            let mut log = lock(&log);
            if let Some(heard) = log
                .heard
                .iter_mut()
                .find(|heard| heard.kind == kind && !heard.taken)
            {
                heard.taken = true;
                found = Some(heard.payload.clone());
            }
            found.is_some()
        });
        self.explain(waited)?;
        found.ok_or_else(|| "no command".into())
    }

    /// The commands of this type so far that the test has not looked at.
    pub fn unread(&self, kind: u32) -> Vec<Vec<u8>> {
        lock(&self.log)
            .heard
            .iter()
            .filter(|heard| heard.kind == kind && !heard.taken)
            .map(|heard| heard.payload.clone())
            .collect()
    }

    /// Clicks the button of the control bar.
    pub fn open(&mut self, id: &str) -> TestResult {
        let clicked = self.client.click(id, |app| {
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
        });
        self.explain(clicked)
    }

    /// Clicks the button with this caption, after the wheel has brought it into view.
    pub fn press(&mut self, caption: &str) -> TestResult {
        let pressed = self
            .client
            .option_press(caption, |app| button_captioned(app, caption));
        self.explain(pressed)
    }

    /// Clicks the control of this name, after the wheel has brought it into view.
    pub fn press_named(&mut self, name: &str) -> TestResult {
        let pressed = self.client.option_press(name, |app| named(app, name));
        self.explain(pressed)
    }

    /// Clicks where the button with this caption is, also when it does not take the click.
    pub fn press_at(&mut self, caption: &str) -> TestResult {
        let place = self
            .client
            .shown(caption, |app| button_captioned(app, caption));
        let (_, place) = self.explain(place)?;
        self.client.player_click_at(place.center())
    }

    /// Waits until the window shows a text with this part.
    pub fn reads(&mut self, part: &str) -> TestResult {
        let read = self.client.option_reads(part);
        self.explain(read)
    }

    /// Waits until the visible texts meet the condition.
    pub fn texts(&mut self, what: &str, ready: impl Fn(&[String]) -> bool) -> TestResult {
        let mut last = Vec::new();
        let waited = self.client.wait(what, |app| {
            last = visible_texts(app);
            ready(&last)
        });
        self.explain(waited)
            .map_err(|error| format!("{error}; texts {last:?}").into())
    }
}

/// Every text with a size that the player can see or scroll to.
pub(in crate::bevy_shell) fn visible_texts(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    world
        .query::<(&Text, &ComputedNode, &InheritedVisibility)>()
        .iter(world)
        .filter(|(_, node, visibility)| visibility.get() && node.size().cmpgt(Vec2::ZERO).all())
        .map(|(text, ..)| text.0.clone())
        .collect()
}
