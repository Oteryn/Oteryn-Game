use crate::play::{Stepper, play_channel, run_session};
use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn::{
    CharacterId, MessageType, capability_tables::GATED, container_tree, decode_wire_envelope,
    item_view,
};
use oteryn_session::{
    Admission, CLIENT_SUPPORTED_CAPABILITIES, CommandStatus, ItemMoveOutcome, Session,
};
use std::{
    collections::VecDeque,
    io,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(serde::Deserialize)]
struct Receipt {
    definition: u32,
    session: String,
    wire: Vec<(bool, Vec<u8>)>,
    equipment: Vec<(u32, u32, u32)>,
    request: Vec<u8>,
    command_id: u64,
    server_sequence: u64,
    status: u32,
    outcome: String,
}

struct Transcript {
    frames: VecDeque<(bool, Vec<u8>)>,
    read_offset: usize,
    write_buffer: Vec<u8>,
    commands: Arc<AtomicUsize>,
    at_command: Arc<AtomicBool>,
}

impl AsyncRead for Transcript {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let Some((false, frame)) = self.frames.front() else {
            // A command barrier releases subsequent server reads only after an
            // actual client write matches the captured outgoing command.
            return Poll::Pending;
        };
        let count = (frame.len() - self.read_offset).min(out.remaining());
        out.put_slice(&frame[self.read_offset..self.read_offset + count]);
        if self.read_offset + count == frame.len() {
            self.frames.pop_front();
            self.at_command.store(
                self.frames.front().is_some_and(|(client, _)| *client),
                Ordering::Release,
            );
            self.read_offset = 0;
        } else {
            self.read_offset += count;
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Transcript {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.write_buffer.extend_from_slice(bytes);
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        let frame = std::mem::take(&mut self.write_buffer);
        if frame.is_empty() {
            return Poll::Ready(Ok(()));
        }
        let body = frame
            .get(4..)
            .ok_or_else(|| io::Error::other("short replay write"))?;
        let envelope =
            decode_wire_envelope(body).map_err(|error| io::Error::other(format!("{error:?}")))?;
        if envelope.message_type() == MessageType::ClientCommand {
            if !self
                .frames
                .front()
                .is_some_and(|(outgoing, captured)| *outgoing && captured == body)
            {
                return Poll::Ready(Err(io::Error::other(
                    "native command differed from the captured wire command",
                )));
            }
            self.frames.pop_front();
            self.at_command.store(false, Ordering::Release);
            self.commands.fetch_add(1, Ordering::Release);
        }
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

async fn read_to_command(
    session: &mut Session<Transcript>,
    at_command: &AtomicBool,
) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while !at_command.load(Ordering::Acquire) {
        if tokio::time::Instant::now() >= deadline {
            return Err("I17c captured command boundary not reached".into());
        }
        session.service_liveness(Duration::from_millis(1)).await?;
    }
    Ok(())
}

async fn load_session(
    receipt: &Receipt,
    commands: Arc<AtomicUsize>,
) -> Result<(Session<Transcript>, usize), Box<dyn std::error::Error>> {
    let mut outgoing = receipt
        .wire
        .iter()
        .filter_map(|(outgoing, body)| outgoing.then_some(body))
        .collect::<Vec<_>>();
    let hotkey = outgoing.pop().ok_or("I17c captured hotkey write missing")?;
    let envelope = decode_wire_envelope(hotkey)?;
    let command = envelope.client_command(envelope.connection_generation())?;
    assert_eq!(
        (command.command_id, command.command_type, command.payload),
        (receipt.command_id, 348, receipt.request.as_slice())
    );
    let at_command = Arc::new(AtomicBool::new(false));
    let wire = Transcript {
        frames: receipt.wire.clone().into(),
        read_offset: 0,
        write_buffer: Vec::new(),
        commands,
        at_command: Arc::clone(&at_command),
    };
    // The local bootstrap write is ignored. All server admission messages and
    // gameplay frames come from the live transcript, including the response.
    let mut session = Session::admit(
        wire,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&[
                0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1,
            ])?,
            admission_material: b"local-replay",
            client_build_id: "i17c-wire-replay",
            supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(2),
        },
    )
    .await?;
    for body in &outgoing {
        read_to_command(&mut session, &at_command).await?;
        let envelope = decode_wire_envelope(body)?;
        let command = envelope.client_command(envelope.connection_generation())?;
        assert_eq!(session.next_command_id(), command.command_id);
        let capability = GATED
            .iter()
            .find_map(|(id, types, _)| {
                (types.contains(&command.command_type) && session.is_selected(*id)).then_some(*id)
            })
            .ok_or("missing selected capability for captured setup command")?;
        session
            .gated_command(capability, command.command_type, command.payload)
            .await?;
        session.take_events();
    }
    read_to_command(&mut session, &at_command).await?;
    assert_eq!(session.next_command_id(), receipt.command_id);
    assert!(session.last_server_sequence() < receipt.server_sequence);
    Ok((session, outgoing.len()))
}

fn require_full_quiver(
    inventory: &item_view::CharacterInventory,
    views: &container_tree::ContainerViews,
) -> Result<(), &'static str> {
    let worn = inventory
        .equipment
        .iter()
        .find(|entry| entry.slot == item_view::EquipmentSlot::LeftHand)
        .ok_or("I17c full quiver replay lost the shield-hand item")?;
    let [view] = views.views.as_slice() else {
        return Err("I17c full quiver replay requires its one live view");
    };
    if view.container_handle != worn.item.handle
        || view.capacity != 6
        || view.entries.len() != 6
        || view.parent_handle.is_some()
        || view.browse.is_some()
    {
        return Err("I17c full quiver replay requires six occupied slots on the worn root quiver");
    }
    Ok(())
}

#[test]
#[ignore = "requires a fresh live I17c receipt capture"]
fn replays_i17c_native_hotkeys_from_live_capture() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::var_os("OTERYN_I17C_CAPTURE").ok_or("missing live I17c capture")?;
    let receipts: Vec<Receipt> = serde_json::from_slice(&std::fs::read(path)?)?;
    assert_eq!(receipts.len(), 10);
    let mut previous = (0, 0);
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    let key = |code| -> Result<NormalizedInputEvent, Box<dyn std::error::Error>> {
        Ok(NormalizedInputEvent::Key {
            code: KeyCode::new(code)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::NONE,
            repeat: false,
        })
    };
    let event = key(58)?;
    let wrong_key = key(59)?;
    let mut session = String::new();
    for (index, receipt) in receipts.into_iter().enumerate() {
        if index == 0 || index == 3 {
            assert!(!receipt.session.is_empty() && receipt.session != session);
            session.clone_from(&receipt.session);
            previous = (0, 0);
        }
        assert_eq!(receipt.session, session);
        assert!(receipt.command_id > previous.0 && receipt.server_sequence > previous.1);
        previous = (receipt.command_id, receipt.server_sequence);
        assert_eq!(receipt.status, CommandStatus::Accepted as u32);
        let expected = match receipt.outcome.as_str() {
            "Moved" => ItemMoveOutcome::Moved,
            "SlotMismatch" => ItemMoveOutcome::SlotMismatch,
            "NoRoom" => ItemMoveOutcome::NoRoom,
            _ => return Err("unknown expected outcome".into()),
        };
        let definition = receipt.definition;
        let dispatched = Arc::new(AtomicUsize::new(0));
        let (native, setup_commands) =
            runtime.block_on(load_session(&receipt, Arc::clone(&dispatched)))??;
        let inventory = Stepper::inventory(&native)
            .ok_or("I17c Session inventory accessor returned no inventory")?;
        let observed: Vec<_> = inventory
            .equipment
            .iter()
            .map(|entry| {
                (
                    entry.slot as u32,
                    entry.item.item_definition_ref.get(),
                    entry.item.count.get(),
                )
            })
            .collect();
        if observed != receipt.equipment {
            return Err(format!("I17c Session equipment accessor mismatch at step {index}: expected={:?}, observed={observed:?}", receipt.equipment).into());
        }
        if index == 9 {
            let views = native
                .container_views()
                .ok_or("I17c Session container views missing")?;
            require_full_quiver(&inventory, views)?;
            assert!(
                require_full_quiver(&inventory, &container_tree::ContainerViews::default())
                    .is_err()
            );
            let mut stale = views.clone();
            stale.views[0].entries.pop();
            assert!(require_full_quiver(&inventory, &stale).is_err());
        }
        let (link, commands, outbox) = play_channel();
        runtime.spawn(run_session(native, commands, outbox))?;
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !link.hotkey_equip_panel().items.contains(&definition) {
            if std::time::Instant::now() >= deadline {
                return Err("native session did not publish bindable items".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(link.hotkey_equip_assign(0, definition));
        assert!(!link.hotkey_equip_input(std::slice::from_ref(&wrong_key)));
        assert!(!link.hotkey_equip_panel().pending);
        assert!(link.hotkey_equip_input(std::slice::from_ref(&event)));
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            let panel = link.hotkey_equip_panel();
            if !panel.pending && dispatched.load(Ordering::Acquire) == setup_commands + 1 {
                assert_eq!(panel.outcome, Some(expected));
                assert!(panel.feedback.is_none());
                break;
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!(
                    "native replay step {} definition {definition}: expected {expected:?}, dispatched={}, panel={panel:?}",
                    index + 1, dispatched.load(Ordering::Acquire),
                ).into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    Ok(())
}
