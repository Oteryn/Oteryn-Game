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
    full_quiver: Option<Vec<(u32, u32)>>,
    displayed_ammo: Option<(u32, u32, u32)>,
    displayed_equipment: Option<Vec<(u32, u32, u32)>>,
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
                session.container_view(intent).await?;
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
        assert!(!crate::play::route_feature_forms(
            &link,
            std::slice::from_ref(&wrong_key)
        ));
        assert!(!link.hotkey_equip_panel().pending);
        let displayed_equipment = || {
            link.inventory_panel().inventory.map(|inventory| {
                let mut slots: Vec<_> = inventory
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
                slots.sort_unstable();
                slots
            })
        };
        assert_eq!(receipt.displayed_ammo.is_some(), index == 8);
        let ammo_visible = || {
            receipt.displayed_ammo.is_none_or(|(quiver, arrow, count)| {
                let Some(inventory) = link.inventory_panel().inventory else {
                    return false;
                };
                let Some(worn) = inventory.equipment.iter().find(|entry| {
                    entry.slot == item_view::EquipmentSlot::LeftHand
                        && entry.item.item_definition_ref.get() == quiver
                }) else {
                    return false;
                };
                if inventory
                    .entries
                    .iter()
                    .any(|item| item.item_definition_ref.get() == arrow)
                {
                    return false;
                }
                link.container_panel().views.is_some_and(|views| {
                    let [view] = views.views.as_slice() else {
                        return false;
                    };
                    let [stack] = view.entries.as_slice() else {
                        return false;
                    };
                    view.container_handle == worn.item.handle
                        && stack.item_definition_ref.get() == arrow
                        && stack.count.get() == count
                })
            })
        };
        if receipt.displayed_ammo.is_some() {
            assert!(
                !ammo_visible(),
                "stale quiver and inventory must fail the ammo oracle"
            );
        }
        let mut expected_display = receipt.displayed_equipment;
        assert_eq!(expected_display.is_some(), index == 2);
        if let Some(expected) = expected_display.as_mut() {
            expected.sort_unstable();
            let mut before = receipt.equipment.clone();
            before.sort_unstable();
            assert_eq!(displayed_equipment().as_ref(), Some(&before));
            assert_ne!(
                &before, expected,
                "stale equipment must fail the display oracle"
            );
        }
        assert!(crate::play::route_feature_forms(
            &link,
            std::slice::from_ref(&event)
        ));
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        loop {
            let panel = link.hotkey_equip_panel();
            if !panel.pending
                && dispatched.load(Ordering::Acquire) == setup_commands + 1
                && ammo_visible()
                && expected_display
                    .as_ref()
                    .is_none_or(|expected| displayed_equipment().as_ref() == Some(expected))
            {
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
