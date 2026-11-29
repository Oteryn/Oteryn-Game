use oteryn_session::test_support::wire::{
    MessageType, decode_command_result, decode_wire_envelope,
};
use oteryn_session::{Admission, CharacterId, Session};
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::io::{AsyncRead, Join, ReadBuf};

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

struct RecordedCommand {
    id: u64,
    kind: u32,
    payload: Vec<u8>,
    reply_sequence: u64,
}

pub(super) struct CorpseWire {
    session: Session<Join<Tape, Vec<u8>>>,
    limit: Arc<AtomicUsize>,
    offsets: BTreeMap<u64, usize>,
    commands: VecDeque<RecordedCommand>,
    runtime: tokio::runtime::Runtime,
    visible: Vec<oteryn_session::WorldSpatialEntity>,
}

impl CorpseWire {
    pub(super) fn open(directory: &Path) -> Result<Self> {
        let server = std::fs::read(directory.join("i07-relog-server.wire"))?;
        let outgoing = std::fs::read(directory.join("i07-relog-client.wire"))?;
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
        let transport = tokio::io::join(
            Tape {
                bytes: server,
                offset: 0,
                limit: limit.clone(),
            },
            Vec::new(),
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
            limit,
            offsets,
            commands,
            runtime,
            visible: Vec::new(),
        })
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
