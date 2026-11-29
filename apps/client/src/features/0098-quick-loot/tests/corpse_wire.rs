use oteryn_session::test_support::wire::{
    MessageType, decode_command_result, decode_wire_envelope,
};
use oteryn_session::{Admission, CharacterId, Session};
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::Path;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, Join, ReadBuf};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Tape {
    bytes: Vec<u8>,
    offset: usize,
    limit: Arc<AtomicUsize>,
}

impl AsyncRead for Tape {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        let end = self
            .limit
            .load(Ordering::Relaxed)
            .min(self.offset + buffer.remaining());
        if end <= self.offset {
            return std::task::Poll::Pending;
        }
        buffer.put_slice(&self.bytes[self.offset..end]);
        self.offset = end;
        std::task::Poll::Ready(Ok(()))
    }
}

#[derive(Clone, Default)]
struct ReplayWrites(Arc<Mutex<Vec<u8>>>);

impl AsyncWrite for ReplayWrites {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
        data: &[u8],
    ) -> std::task::Poll<io::Result<usize>> {
        let mut bytes = self.0.lock().map_err(|_| io::Error::other("replay writes poisoned"))?;
        bytes.extend_from_slice(data);
        std::task::Poll::Ready(Ok(data.len()))
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

struct RecordedCommand {
    id: u64,
    kind: u32,
    payload: Vec<u8>,
    reply_sequence: u64,
}

pub(super) struct CapturedSession {
    session: Session<Join<Tape, ReplayWrites>>,
    writes: ReplayWrites,
    limit: Arc<AtomicUsize>,
    offsets: BTreeMap<u64, usize>,
    commands: VecDeque<RecordedCommand>,
    runtime: tokio::runtime::Runtime,
    visible: Vec<oteryn_session::WorldSpatialEntity>,
}

impl CapturedSession {
    pub(super) fn open(directory: &Path, label: &str) -> Result<Self> {
        let server = std::fs::read(directory.join(format!("i07-{label}-server.wire")))?;
        let outgoing = std::fs::read(directory.join(format!("i07-{label}-client.wire")))?;
        let character = std::fs::read(directory.join("i07-relog-character.bin"))?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?;
        let (offsets, commands, snapshot_end) = runtime.block_on(async {
            let mut remaining = server.as_slice();
            let mut offsets = BTreeMap::new();
            let mut replies = BTreeMap::new();
            let mut snapshot_end = None;
            while !remaining.is_empty() {
                let frame = oteryn_session::read_frame(&mut remaining).await?;
                let envelope = decode_wire_envelope(&frame)?;
                let offset = server.len() - remaining.len();
                if envelope.message_type() == MessageType::SnapshotCommit {
                    snapshot_end.get_or_insert(offset);
                }
                if envelope.server_sequence() != 0 {
                    offsets.insert(envelope.server_sequence(), offset);
                }
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload())?;
                    if replies
                        .insert(result.command_id, envelope.server_sequence())
                        .is_some()
                    {
                        return Err("duplicate command result in corpse replay capture".into());
                    }
                }
            }
            let mut remaining = outgoing.as_slice();
            let mut commands = VecDeque::new();
            while !remaining.is_empty() {
                let frame = oteryn_session::read_frame(&mut remaining).await?;
                let envelope = decode_wire_envelope(&frame)?;
                match envelope.message_type() {
                    MessageType::ClientCommand => {
                        let command = envelope.client_command(envelope.connection_generation())?;
                        commands.push_back(RecordedCommand {
                            id: command.command_id,
                            kind: command.command_type,
                            payload: command.payload.to_vec(),
                            reply_sequence: replies
                                .remove(&command.command_id)
                                .ok_or("captured corpse replay command missing result")?,
                        });
                    }
                    MessageType::LivenessAck => {}
                    _ => return Err("unexpected outbound frame in corpse replay capture".into()),
                }
            }
            if !replies.is_empty() || commands.is_empty() {
                return Err("incomplete captured corpse command exchanges".into());
            }
            Ok::<_, Box<dyn std::error::Error>>((
                offsets,
                commands,
                snapshot_end.ok_or("corpse replay missing admission snapshot")?,
            ))
        })?;
        let limit = Arc::new(AtomicUsize::new(snapshot_end));
        let writes = ReplayWrites::default();
        let transport = tokio::io::join(
            Tape {
                bytes: server,
                offset: 0,
                limit: limit.clone(),
            },
            writes.clone(),
        );
        let session = runtime.block_on(Session::admit(
            transport,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(&character)?,
                admission_material: b"offline-capture",
                client_build_id: "oteryn-dev-client/world-qualification",
                supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(1),
            },
        ))?;
        Ok(Self {
            session,
            writes,
            limit,
            offsets,
            commands,
            runtime,
            visible: Vec::new(),
        })
    }

    pub(super) fn require_session(&self, expected: &str) -> Result<()> {
        let bytes = self.session.join_snapshot().game_session_id.as_bytes();
        let mut actual = String::with_capacity(36);
        use std::fmt::Write as _;
        for (index, byte) in bytes.iter().enumerate() {
            if matches!(index, 4 | 6 | 8 | 10) {
                actual.push('-');
            }
            write!(&mut actual, "{byte:02x}")?;
        }
        if actual != expected {
            return Err("replay capture session differs from the live probe".into());
        }
        Ok(())
    }

    pub(super) fn inventory(&self) -> Option<&oteryn_session::CharacterInventory> {
        self.session.inventory()
    }

    pub(super) fn entities(&self) -> Option<&oteryn_session::WorldEntities> {
        self.session.world_entities()
    }

    pub(super) fn initialize(&mut self, outbox: &crate::play::Outbox) {
        use crate::play::session_loop::Stepper;
        let _runtime = self.runtime.enter();
        // Mount the row's panels and map through their normal admission handlers.
        // Other panels would add background requests absent from this row's capture.
        outbox.map_initialize(
            self.session.feature_snapshot(17),
            self.session.world_position(),
        );
        outbox.discovery_initialize(&self.session);
        outbox.store_initialize(
            self.session.server_mechanic_selected(154),
            self.session.feature_selected(450),
        );
        outbox.inventory_initialize(
            Stepper::inventory(&self.session),
            self.session.item_count_selected(),
        );
        crate::play::session_stepper::publish(&mut self.session, outbox, &mut self.visible);
    }

    pub(super) fn setup_before(
        &mut self,
        command_id: u64,
        outbox: &crate::play::Outbox,
    ) -> Result<()> {
        if let Some(sequence) = self
            .commands
            .iter()
            .take_while(|command| command.id < command_id)
            .last()
            .map(|command| command.reply_sequence)
        {
            self.advance_to(sequence, outbox)?;
        }
        if self.commands.front().map(|command| command.id) != Some(command_id) {
            return Err(format!("captured replay missing next command {command_id}").into());
        }
        Ok(())
    }

    pub(super) fn restore_on_admission(
        self,
        command_id: u64,
        sequence: u64,
    ) -> Result<(
        oteryn_client_ui::quick_loot::Panel,
        Option<oteryn_session::CharacterInventory>,
    )> {
        use crate::play::session_loop::Stepper;
        let (link, commands, outbox) = crate::play::play_channel();
        let first = if self.session.daily_reward_selected() {
            command_id
                .checked_sub(1)
                .ok_or("missing Returner command")?
        } else {
            command_id
        };
        if self.session.next_command_id() != first {
            return Err("I07 native admission capture has commands before restore setup".into());
        }
        let expected = self
            .commands
            .iter()
            .find(|command| command.id == command_id && command.reply_sequence == sequence)
            .ok_or("I07 native admission capture lacks the bound restore command")?;
        self.set_limit(sequence)?;
        let session = self.session;
        let writes = self.writes;
        let actor = session.world_spatial().actor_position;
        let mut view = crate::play::PlayView::new(
            oteryn_renderer::TileCoord::new(actor.x, actor.y),
            actor.floor,
            &[],
        )?;
        view.use_shared_frontend();
        self.runtime.block_on(async move {
            let task = tokio::spawn(crate::play::session_loop::run_session(
                session, commands, outbox,
            ));
            let panel = tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    view.tick(&link)
                        .map_err(|error| format!("I07 admission presentation failed: {error:?}"))?;
                    let panel = link.quick_loot_panel();
                    if panel.filter_mode.is_some() {
                        break Ok::<_, String>(panel);
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await;
            task.abort();
            let panel = panel
                .map_err(|_| "I07 shipped admission did not restore the captured settings")??;
            let bytes = writes.0.lock().map_err(|_| "I07 replay writes poisoned")?.clone();
            let mut remaining = bytes.as_slice();
            let mut seen = false;
            while !remaining.is_empty() {
                let frame = oteryn_session::read_frame(&mut remaining).await?;
                let envelope = decode_wire_envelope(&frame)?;
                if envelope.message_type() != MessageType::ClientCommand {
                    continue;
                }
                let command = envelope.client_command(envelope.connection_generation())?;
                if command.command_type == expected.kind {
                    if seen || command.command_id != expected.id || command.payload != expected.payload {
                        return Err("I07 native admission emitted an extra or mismatched restore request".into());
                    }
                    seen = true;
                }
            }
            if !seen {
                return Err("I07 native admission did not emit the captured restore request".into());
            }
            Ok((panel, link.inventory_panel().inventory))
        })
    }

    pub(super) fn restore(
        &mut self,
        command_id: u64,
        sequence: u64,
        outbox: &crate::play::Outbox,
    ) -> Result<()> {
        self.setup_before(command_id, outbox)?;
        let command = self
            .commands
            .pop_front()
            .ok_or("capture omitted restore command")?;
        if command.reply_sequence != sequence {
            return Err("capture restore sequence mismatch".into());
        }
        self.set_limit(sequence)?;
        self.runtime
            .block_on(outbox.restore_quick_loot(&mut self.session))?;
        if self.session.last_server_sequence() != sequence
            || self.session.next_command_id() != command_id + 1
        {
            return Err("native restore did not consume the captured result".into());
        }
        Ok(())
    }

    pub(super) fn advance_to(&mut self, sequence: u64, outbox: &crate::play::Outbox) -> Result<()> {
        self.set_limit(sequence)?;
        while self
            .commands
            .front()
            .is_some_and(|command| command.reply_sequence <= sequence)
        {
            let command = self.commands.pop_front().expect("command checked above");
            if self.session.next_command_id() != command.id {
                return Err("corpse replay setup command ID mismatch".into());
            }
            let result = self.runtime.block_on(
                self.session
                    .replay_recorded_setup_command(command.kind, &command.payload),
            )?;
            if (result.command_id, result.server_sequence) != (command.id, command.reply_sequence) {
                return Err("corpse replay setup result correlation mismatch".into());
            }
        }
        if self.session.last_server_sequence() < sequence {
            self.runtime
                .block_on(self.session.service_liveness(Duration::from_millis(20)))?;
        }
        if self.session.last_server_sequence() != sequence {
            return Err("corpse replay did not reach its exact publication sequence".into());
        }
        let _runtime = self.runtime.enter();
        crate::play::session_stepper::publish(&mut self.session, outbox, &mut self.visible);
        Ok(())
    }

    fn set_limit(&self, sequence: u64) -> Result<()> {
        self.limit.store(
            *self
                .offsets
                .get(&sequence)
                .ok_or("corpse replay missing server sequence")?,
            Ordering::Relaxed,
        );
        Ok(())
    }

    pub(super) fn click(
        &mut self,
        request: &oteryn_client_runtime::server_mechanic::ServerMechanicCommand,
        outbox: &crate::play::Outbox,
        expected_sequence: u64,
    ) -> Result<oteryn_session::GatedCommandResult> {
        use crate::play::session_loop::Stepper;
        let command = self
            .commands
            .pop_front()
            .ok_or("corpse replay exhausted commands")?;
        if command.id != self.session.next_command_id()
            || command.kind != request.command_type
            || command.payload != request.payload
            || command.reply_sequence != expected_sequence
        {
            return Err("native corpse menu command differs from the captured command".into());
        }
        self.set_limit(expected_sequence)?;
        let result = self
            .runtime
            .block_on(self.session.server_mechanic(request))?;
        if (result.command_id, result.server_sequence) != (command.id, expected_sequence) {
            return Err("corpse replay native command result correlation mismatch".into());
        }
        let _runtime = self.runtime.enter();
        crate::play::session_stepper::publish(&mut self.session, outbox, &mut self.visible);
        crate::play::session_loop::route_server_mechanic_reply(outbox, request, &result);
        Ok(result)
    }
}
