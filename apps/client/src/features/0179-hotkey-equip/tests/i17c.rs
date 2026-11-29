#![cfg(bevy_shell)]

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

#[derive(Clone, serde::Deserialize)]
struct Receipt {
    definition: u32,
    session: String,
    wire: Vec<(bool, Vec<u8>)>,
    equipment: Vec<(u32, u32, u32)>,
    full_quiver: Option<Vec<(u32, u32)>>,
    displayed_inventory: Vec<u8>,
    displayed_containers: Option<Vec<u8>>,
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
    drained: Arc<AtomicBool>,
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
            self.drained
                .store(self.frames.is_empty(), Ordering::Release);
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
    drained: Arc<AtomicBool>,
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
        (command.command_id, command.command_type),
        (receipt.command_id, 348)
    );
    let at_command = Arc::new(AtomicBool::new(false));
    let wire = Transcript {
        frames: receipt.wire.clone().into(),
        read_offset: 0,
        write_buffer: Vec::new(),
        commands,
        at_command: Arc::clone(&at_command),
        drained,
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
        match command.command_type {
            item_view::COMMAND_TYPE_ITEM_MOVE_INTENT => {
                let (intent, count) = item_view::decode_item_move_intent_with_count_for(
                    command.payload,
                    item_view::ItemMoveSelection {
                        equip_drop: session.is_selected(12),
                        container_tree: session.is_selected(14),
                        world_interaction: session.is_selected(11),
                        manual_sort: session.is_selected(510),
                    },
                )
                .map_err(oteryn_session::SessionError::ItemView)?;
                let response = session
                    .move_item_counted(oteryn_session::item_movement::MoveRequest {
                        source: intent.source,
                        destination: intent.destination,
                        count: count.map(u32::from),
                    })
                    .await?;
                if response.outcome != ItemMoveOutcome::Moved {
                    return Err(format!(
                        "I17c setup move command {}: expected Moved, got {:?}",
                        command.command_id, response.outcome
                    )
                    .into());
                }
            }
            container_tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT => {
                let intent = container_tree::decode_container_view_intent(command.payload)
                    .map_err(oteryn_session::SessionError::ItemView)?;
                let outcome = session.container_view(intent).await?;
                if !matches!(intent, container_tree::ContainerViewIntent::Open { .. })
                    || outcome != Some(container_tree::ContainerViewOutcome::Opened)
                {
                    return Err(format!(
                        "I17c setup container command {}: expected Opened, got {outcome:?}",
                        command.command_id
                    )
                    .into());
                }
            }
            _ => {
                let capability = GATED
                    .iter()
                    .find_map(|(id, types, _)| {
                        (types.contains(&command.command_type) && session.is_selected(*id))
                            .then_some(*id)
                    })
                    .ok_or("missing selected capability for captured setup command")?;
                session
                    .gated_command(capability, command.command_type, command.payload)
                    .await?;
            }
        }
        session.take_events();
    }
    read_to_command(&mut session, &at_command).await?;
    assert_eq!(session.next_command_id(), receipt.command_id);
    assert!(session.last_server_sequence() < receipt.server_sequence);
    Ok((session, outgoing.len()))
}

// I17c records no commands from unrelated shell features. Keep those startup
// queries out of the journey while delegating state and commands to the actual
// production Session Stepper adapter.
struct HotkeySession(Session<Transcript>);

impl Stepper for HotkeySession {
    fn hotkey_equip_items(&self) -> Vec<u32> {
        Stepper::hotkey_equip_items(&self.0)
    }

    fn inventory(&self) -> Option<item_view::CharacterInventory> {
        Stepper::inventory(&self.0)
    }

    fn container_views(&self) -> Option<container_tree::ContainerViews> {
        Stepper::container_views(&self.0)
    }

    fn server_mechanic_selected(&self, capability: u32) -> bool {
        capability == 179 && Stepper::server_mechanic_selected(&self.0, capability)
    }

    fn feature_selected(&self, capability: u32) -> bool {
        capability == oteryn_session::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1
            && Stepper::feature_selected(&self.0, capability)
    }

    async fn server_mechanic(
        &mut self,
        command: &oteryn_client_runtime::server_mechanic::ServerMechanicCommand,
    ) -> Result<
        oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
        oteryn_session::SessionError,
    > {
        let result = Stepper::server_mechanic(&mut self.0, command).await;
        if let Err(error) = &result {
            eprintln!("I17c production command response failed: {error}");
        }
        result
    }

    async fn serve(&mut self, duration: Duration) -> Result<(), oteryn_session::SessionError> {
        Stepper::serve(&mut self.0, duration).await
    }

    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        Stepper::drain(&mut self.0)
    }

    async fn step(
        &mut self,
        direction: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Stepper::step(&mut self.0, direction).await
    }

    async fn combat(
        &mut self,
        command: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Stepper::combat(&mut self.0, command).await
    }

    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Stepper::logout(&mut self.0).await
    }
}

fn require_full_quiver(
    inventory: &item_view::CharacterInventory,
    views: &container_tree::ContainerViews,
    expected: &[(u32, u32)],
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
    let mut observed: Vec<_> = view
        .entries
        .iter()
        .map(|item| (item.item_definition_ref.get(), item.count.get()))
        .collect();
    observed.sort_unstable();
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    if observed != expected {
        return Err("I17c full quiver replay contents differ from the fixture oracle");
    }
    Ok(())
}

fn replace_setup_open_with_stale(receipt: &mut Receipt) -> Result<u64, Box<dyn std::error::Error>> {
    use container_tree::{ContainerViewOutcome, encode_container_view_result};
    use oteryn_protocol_oteryn::{decode_command_result, encode_command_result};

    let mut open_id = None;
    for (outgoing, frame) in &mut receipt.wire {
        if *outgoing {
            let envelope = decode_wire_envelope(frame)?;
            let command = envelope.client_command(envelope.connection_generation())?;
            if command.command_type == container_tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT {
                open_id = Some(command.command_id);
            }
            continue;
        }
        let Some(id) = open_id else { continue };
        let envelope = decode_wire_envelope(&frame[4..])?;
        if envelope.message_type() != MessageType::CommandResult {
            continue;
        }
        let result = decode_command_result(envelope.payload())?;
        if result.command_id != id {
            continue;
        }
        assert_eq!(
            container_tree::decode_container_view_result(result.payload)
                .map_err(oteryn_session::SessionError::ItemView)?,
            ContainerViewOutcome::Opened
        );
        let body = encode_command_result(
            envelope.connection_generation(),
            envelope.server_sequence(),
            id,
            result.status,
            &encode_container_view_result(ContainerViewOutcome::Stale),
        )?;
        *frame = [u32::try_from(body.len())?.to_be_bytes().as_slice(), &body].concat();
        return Ok(id);
    }
    Err("no setup quiver open to mutate".into())
}

fn panel_custody_matches(
    link: &crate::play::PlayLink,
    inventory: &item_view::CharacterInventory,
    containers: Option<&container_tree::ContainerViews>,
) -> bool {
    link.inventory_panel().inventory.as_ref() == Some(inventory)
        && link.container_panel().views.as_ref() == containers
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
        let drained = Arc::new(AtomicBool::new(false));
        let (native, setup_commands) = runtime.block_on(load_session(
            &receipt,
            Arc::clone(&dispatched),
            Arc::clone(&drained),
        ))??;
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
        if index == 7 {
            // Preserve every subsequent frame while changing only the open reply.
            let mut refused = receipt.clone();
            let id = replace_setup_open_with_stale(&mut refused)?;
            let refused = runtime.block_on(load_session(
                &refused,
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicBool::new(false)),
            ))?;
            match refused {
                Err(error) => assert_eq!(
                    error.to_string(),
                    format!("I17c setup container command {id}: expected Opened, got Some(Stale)")
                ),
                Ok(_) => return Err("replay accepted a refused setup quiver open".into()),
            }
        }
        if index == 9 {
            let views = native
                .container_views()
                .ok_or("I17c Session container views missing")?;
            let expected = receipt
                .full_quiver
                .as_deref()
                .ok_or("missing full quiver oracle")?;
            require_full_quiver(&inventory, views, expected)?;
            let mut mergeable = views.clone();
            let blocked =
                std::num::NonZeroU32::new(definition).ok_or("invalid blocked ammo reference")?;
            mergeable.views[0].entries[0].item_definition_ref = blocked;
            mergeable.views[0].entries[0].count = std::num::NonZeroU32::MIN;
            assert!(require_full_quiver(&inventory, &mergeable, expected).is_err());
            assert!(
                require_full_quiver(
                    &inventory,
                    &container_tree::ContainerViews::default(),
                    expected
                )
                .is_err()
            );
            let mut stale = views.clone();
            stale.views[0].entries.pop();
            assert!(require_full_quiver(&inventory, &stale, expected).is_err());
        }
        let (link, commands, outbox) = play_channel();
        let tiered = native
            .is_selected(oteryn_session::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1);
        runtime.spawn(run_session(HotkeySession(native), commands, outbox))?;
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !link.hotkey_equip_panel().items.contains(&definition) {
            if std::time::Instant::now() >= deadline {
                return Err("native session did not publish bindable items".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let panel = link.hotkey_equip_panel();
        assert!(
            panel.selected,
            "production adapter disabled negotiated hotkey equip"
        );
        assert_eq!(
            panel.tiered, tiered,
            "production tier selection differs from wire"
        );
        assert!(link.hotkey_equip_assign(0, definition));
        let expected_inventory = item_view::decode_character_inventory_with_appearances(
            &receipt.displayed_inventory,
            true,
            true,
        )
        .map_err(oteryn_session::SessionError::ItemView)?;
        let expected_containers = receipt
            .displayed_containers
            .as_deref()
            .map(|bytes| {
                container_tree::decode_container_views_with_appearances(bytes, true, true, true)
            })
            .transpose()
            .map_err(oteryn_session::SessionError::ItemView)?;
        assert_eq!(link.inventory_panel().inventory.as_ref(), Some(&inventory));
        assert_eq!(
            inventory == expected_inventory,
            expected != ItemMoveOutcome::Moved,
            "step {index}: the live hotkey must change custody exactly when it moves an item"
        );
        let mut shell = crate::bevy_shell::I17cReplayShell::new(link)?;
        shell.route_input(&wrong_key);
        assert!(!shell.link().hotkey_equip_panel().pending);
        assert_eq!(dispatched.load(Ordering::Acquire), setup_commands);
        shell.route_input(&event);
        let link = shell.link();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            let panel = link.hotkey_equip_panel();
            if !panel.pending
                && dispatched.load(Ordering::Acquire) == setup_commands + 1
                && drained.load(Ordering::Acquire)
                && panel_custody_matches(link, &expected_inventory, expected_containers.as_ref())
            {
                assert_eq!(panel.outcome, Some(expected));
                assert!(panel.feedback.is_none());
                if index == 8 {
                    let mut forged = expected_containers.clone().ok_or("missing arrow view")?;
                    let stack = &mut forged.views[0].entries[0];
                    stack.handle = if stack.handle == item_view::ItemHandle::MIN {
                        item_view::ItemHandle::MAX
                    } else {
                        item_view::ItemHandle::MIN
                    };
                    assert!(
                        !panel_custody_matches(link, &expected_inventory, Some(&forged)),
                        "a different arrow handle must fail the native panel oracle"
                    );
                }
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
