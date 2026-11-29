// The TLS capture contains every byte the live Session consumed through pickup.
// Gate the pickup response until the production drag submits its actual command.
use super::i18b::ReplayError;
use oteryn_session::test_support::wire::{self, MessageType, item_view};
use oteryn_session::{Admission, CharacterId, Session, SessionEvent, read_frame};
use std::io;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub(super) struct ReplayWire {
    server: Vec<u8>,
    expected: Vec<u8>,
    state: Arc<Mutex<Position>>,
}

#[derive(Default)]
struct Position {
    read: usize,
    written: usize,
    available: usize,
    bootstrap_written: bool,
}

impl AsyncRead for ReplayWire {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?;
        let end = state.available.min(state.read + buffer.remaining());
        if state.read == end {
            return Poll::Pending;
        }
        buffer.put_slice(&self.server[state.read..end]);
        state.read = end;
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for ReplayWire {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?;
        if state.bootstrap_written {
            let end = state.written + bytes.len();
            if self.expected.get(state.written..end) != Some(bytes) {
                return Poll::Ready(Err(io::Error::other(
                    "client command differs from live capture",
                )));
            }
            state.written = end;
        }
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.state
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?
            .bootstrap_written = true;
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

pub(super) struct Capture {
    pub session: Session<ReplayWire>,
    pub published: Vec<SessionEvent>,
    state: Arc<Mutex<Position>>,
    server_len: usize,
    commands_len: usize,
}

impl Capture {
    pub async fn before_pickup(
        root: &Path,
        character: &[u8],
        drop_boundary: usize,
        timeout: Duration,
    ) -> Result<Self, ReplayError> {
        let server = std::fs::read(root.join("i18b-server.bin"))?;
        let commands = std::fs::read(root.join("i18b-commands.bin"))?;
        if !(0 < drop_boundary && drop_boundary < server.len()) || commands.is_empty() {
            return Err("empty or incomplete I18b wire transcript".into());
        }
        let state = Arc::new(Mutex::new(Position {
            available: drop_boundary,
            ..Position::default()
        }));
        let mut session = Session::admit(
            ReplayWire {
                server: server.clone(),
                expected: commands.clone(),
                state: state.clone(),
            },
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: CharacterId::decode(character)?,
                admission_material: b"qualification replay",
                client_build_id: "oteryn-dev-client/world-qualification",
                supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: timeout,
            },
        )
        .await?;
        let selection = item_view::ItemMoveSelection {
            equip_drop: session.is_selected(12),
            container_tree: session.is_selected(14),
            world_interaction: session.is_selected(11),
            manual_sort: session.is_selected(510),
        };
        let mut unread = commands.as_slice();
        let mut setup = Vec::new();
        while !unread.is_empty() {
            let frame = read_frame(&mut unread).await?;
            let envelope = wire::decode_wire_envelope(&frame)?;
            if envelope.message_type() != MessageType::ClientCommand {
                continue;
            }
            let command = envelope.client_command(envelope.connection_generation())?;
            if command.command_type == item_view::COMMAND_TYPE_ITEM_MOVE_INTENT {
                let (intent, count) =
                    item_view::decode_item_move_intent_with_count_for(command.payload, selection)
                        .map_err(|error| format!("captured move: {error:?}"))?;
                if intent.destination == item_view::ItemMoveDestination::MainBackpack {
                    break;
                }
                let result = session
                    .move_item_counted(oteryn_session::item_movement::MoveRequest {
                        source: intent.source,
                        destination: intent.destination,
                        count,
                    })
                    .await?;
                setup.push(result.outcome);
            } else {
                use wire::{browse_field, item_look};
                let capability = match command.command_type {
                    browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT => {
                        browse_field::CAPABILITY_BROWSE_FIELD_V1
                    }
                    kind if Some(kind) == item_look::ITEM_LOOK_COMMAND_ID => {
                        item_look::ITEM_LOOK_CAPABILITY_ID.ok_or("item Look capability")?
                    }
                    kind => return Err(format!("unexpected captured setup command {kind}").into()),
                };
                let result = session
                    .gated_command(capability, command.command_type, command.payload)
                    .await?;
                if result.status != wire::CommandStatus::Accepted {
                    return Err("captured setup query was refused".into());
                }
            }
        }
        if setup
            != [
                item_view::ItemMoveOutcome::NotSupported,
                item_view::ItemMoveOutcome::Moved,
            ]
        {
            return Err("absent captured refusal or physical drop".into());
        }
        session.service_liveness(Duration::from_millis(20)).await?;
        if state
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?
            .read
            != drop_boundary
        {
            return Err("production decoder left unread pre-pickup frames".into());
        }
        let published = session.take_events();
        Ok(Self {
            session,
            published,
            state,
            server_len: server.len(),
            commands_len: commands.len(),
        })
    }

    pub fn allow_pickup(&self) -> io::Result<()> {
        self.state
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?
            .available = self.server_len;
        Ok(())
    }

    pub fn verify_complete(&self) -> io::Result<()> {
        let state = self
            .state
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?;
        if state.read != self.server_len || state.written != self.commands_len {
            return Err(io::Error::other(
                "production pickup did not consume the exact live transcript",
            ));
        }
        Ok(())
    }
}
