#![cfg(bevy_shell)]

use crate::play::{I17cPublication, Stepper, play_channel, run_session};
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
use winit::keyboard::KeyCode;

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
    reads: Arc<AtomicUsize>,
    read_limit: Arc<AtomicUsize>,
}

impl AsyncRead for Transcript {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.reads.load(Ordering::Acquire) >= self.read_limit.load(Ordering::Acquire) {
            return Poll::Pending;
        }
        let Some((false, frame)) = self.frames.front() else {
            // A command barrier releases subsequent server reads only after an
            // actual client write matches the captured outgoing command.
            return Poll::Pending;
        };
        let count = (frame.len() - self.read_offset).min(out.remaining());
        out.put_slice(&frame[self.read_offset..self.read_offset + count]);
        if self.read_offset + count == frame.len() {
            self.frames.pop_front();
            self.reads.fetch_add(1, Ordering::Release);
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

async fn admit_session(
    receipt: &Receipt,
    commands: Arc<AtomicUsize>,
    drained: Arc<AtomicBool>,
    reads: Arc<AtomicUsize>,
    read_limit: Arc<AtomicUsize>,
) -> Result<(Session<Transcript>, Arc<AtomicBool>), Box<dyn std::error::Error>> {
    let at_command = Arc::new(AtomicBool::new(false));
    let wire = Transcript {
        frames: receipt.wire.clone().into(),
        read_offset: 0,
        write_buffer: Vec::new(),
        commands,
        at_command: Arc::clone(&at_command),
        drained,
        reads,
        read_limit,
    };
    // The local bootstrap write is ignored. All server admission messages and
    // gameplay frames come from the live transcript, including the response.
    let session = Session::admit(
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
    Ok((session, at_command))
}

async fn setup_command(
    session: &mut Session<Transcript>,
    body: &[u8],
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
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
        348 => return Err("hotkey must be driven by native keyboard ingress".into()),
        _ => {
            let capability = GATED
                .iter()
                .find_map(|(id, types, _)| {
                    (types.contains(&command.command_type) && session.is_selected(*id))
                        .then_some(*id)
                })
                .ok_or("missing selected capability for captured setup command")?;
            let response = session
                .gated_command(capability, command.command_type, command.payload)
                .await?;
            let stats_busy = command.command_type
                == oteryn_protocol_oteryn::cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB
                && response.status == CommandStatus::Rejected
                && response.payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL;
            if response.status != CommandStatus::Accepted && !stats_busy {
                return Err(
                    format!("I17c setup command {} was refused", command.command_id).into(),
                );
            }
        }
    }
    Ok(())
}

// I17c records no commands from unrelated shell features. Keep those startup
// queries out of the journey while delegating state and commands to the actual
// production Session Stepper adapter.
struct HotkeySession {
    session: Session<Transcript>,
    commands: Arc<AtomicUsize>,
    at_command: Arc<AtomicBool>,
    setup_limit: Arc<AtomicUsize>,
    outgoing: Vec<Vec<u8>>,
    reads: Arc<AtomicUsize>,
    published: Arc<AtomicUsize>,
}

impl Stepper for HotkeySession {
    fn hotkey_equip_items(&self) -> Vec<u32> {
        Stepper::hotkey_equip_items(&self.session)
    }

    fn inventory(&self) -> Option<item_view::CharacterInventory> {
        Stepper::inventory(&self.session)
    }

    fn container_views(&self) -> Option<container_tree::ContainerViews> {
        Stepper::container_views(&self.session)
    }

    fn server_mechanic_selected(&self, capability: u32) -> bool {
        capability == 179 && Stepper::server_mechanic_selected(&self.session, capability)
    }

    fn feature_selected(&self, capability: u32) -> bool {
        capability == oteryn_session::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1
            && Stepper::feature_selected(&self.session, capability)
    }

    async fn server_mechanic(
        &mut self,
        command: &oteryn_client_runtime::server_mechanic::ServerMechanicCommand,
    ) -> Result<
        oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
        oteryn_session::SessionError,
    > {
        let result = Stepper::server_mechanic(&mut self.session, command).await;
        if let Err(error) = &result {
            eprintln!("I17c production command response failed: {error}");
        }
        result
    }

    async fn serve(&mut self, duration: Duration) -> Result<(), oteryn_session::SessionError> {
        self.published
            .store(self.reads.load(Ordering::Acquire), Ordering::Release);
        let index = self.commands.load(Ordering::Acquire);
        if self.at_command.load(Ordering::Acquire)
            && index < self.setup_limit.load(Ordering::Acquire)
        {
            let body = &self.outgoing[index];
            return setup_command(&mut self.session, body)
                .await
                .map_err(|error| oteryn_session::SessionError::Io(io::Error::other(error)));
        }
        Stepper::serve(&mut self.session, duration).await
    }

    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        Stepper::drain(&mut self.session)
    }

    async fn step(
        &mut self,
        direction: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Stepper::step(&mut self.session, direction).await
    }

    async fn combat(
        &mut self,
        command: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Stepper::combat(&mut self.session, command).await
    }

    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Stepper::logout(&mut self.session).await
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
    let runtime = oteryn_client_runtime::ClientRuntime::new()?;
    for group in [&receipts[..3], &receipts[3..]] {
        let last = group.last().ok_or("I17c session capture empty")?;
        assert!(!last.session.is_empty());
        let dispatched = Arc::new(AtomicUsize::new(0));
        let drained = Arc::new(AtomicBool::new(false));
        let setup_limit = Arc::new(AtomicUsize::new(0));
        let reads = Arc::new(AtomicUsize::new(0));
        let published = Arc::new(AtomicUsize::new(0));
        let read_limit = Arc::new(AtomicUsize::new(
            group[0].wire.iter().filter(|(client, _)| !*client).count(),
        ));
        let (native, at_command) = runtime.block_on(admit_session(
            last,
            Arc::clone(&dispatched),
            Arc::clone(&drained),
            Arc::clone(&reads),
            Arc::clone(&read_limit),
        ))??;
        let outgoing: Vec<_> = last
            .wire
            .iter()
            .filter_map(|(client, body)| client.then(|| body.clone()))
            .collect();
        let tiered = native
            .is_selected(oteryn_session::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1);
        let (link, commands, outbox) = play_channel();
        runtime.spawn(run_session(
            HotkeySession {
                session: native,
                commands: Arc::clone(&dispatched),
                at_command: Arc::clone(&at_command),
                setup_limit: Arc::clone(&setup_limit),
                outgoing: outgoing.clone(),
                reads: Arc::clone(&reads),
                published: Arc::clone(&published),
            },
            commands,
            outbox,
        ))?;
        let mut shell = crate::bevy_shell::I17cReplayShell::new(link)?;
        let mut previous = (0, 0);
        for receipt in group {
            assert_eq!(receipt.session, last.session);
            assert!(receipt.command_id > previous.0 && receipt.server_sequence > previous.1);
            previous = (receipt.command_id, receipt.server_sequence);
            assert_eq!(receipt.status, CommandStatus::Accepted as u32);
            assert!(last.wire.starts_with(&receipt.wire));
            let boundary = receipt.wire.iter().filter(|(client, _)| *client).count() - 1;
            let envelope = decode_wire_envelope(&outgoing[boundary])?;
            let command = envelope.client_command(envelope.connection_generation())?;
            assert_eq!(
                (command.command_id, command.command_type),
                (receipt.command_id, 348)
            );

            let reads_before = last
                .wire
                .iter()
                .take_while(|(client, body)| !(*client && body == &outgoing[boundary]))
                .filter(|(client, _)| !*client)
                .count();
            let reads_after = receipt.wire.iter().filter(|(client, _)| !*client).count();
            read_limit.store(reads_after, Ordering::Release);
            setup_limit.store(boundary, Ordering::Release);
            wait_for(
                || {
                    dispatched.load(Ordering::Acquire) == boundary
                        && at_command.load(Ordering::Acquire)
                        && published.load(Ordering::Acquire) >= reads_before
                },
                "setup command boundary",
            )?;

            let link = shell.link();
            let panel = link.hotkey_equip_panel();
            assert!(panel.selected && panel.items.contains(&receipt.definition));
            assert_eq!(panel.tiered, tiered);
            let before = link
                .inventory_panel()
                .inventory
                .ok_or("missing pre-hotkey inventory")?;
            let before_containers = link.container_panel().views;
            let observed: Vec<_> = before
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
            assert_eq!(observed, receipt.equipment);
            if let Some(expected) = &receipt.full_quiver {
                require_full_quiver(
                    &before,
                    before_containers
                        .as_ref()
                        .ok_or("missing full quiver view")?,
                    expected,
                )?;
            }
            assert!(link.hotkey_equip_assign(0, receipt.definition));
            let expected = match receipt.outcome.as_str() {
                "Moved" => ItemMoveOutcome::Moved,
                "SlotMismatch" => ItemMoveOutcome::SlotMismatch,
                "NoRoom" => ItemMoveOutcome::NoRoom,
                _ => return Err("unknown expected outcome".into()),
            };
            let inventory = item_view::decode_character_inventory_with_appearances(
                &receipt.displayed_inventory,
                true,
                true,
            )
            .map_err(oteryn_session::SessionError::ItemView)?;
            let containers = receipt
                .displayed_containers
                .as_deref()
                .map(|bytes| {
                    container_tree::decode_container_views_with_appearances(bytes, true, true, true)
                })
                .transpose()
                .map_err(oteryn_session::SessionError::ItemView)?;
            assert_eq!(before == inventory, expected != ItemMoveOutcome::Moved);
            link.take_i17c_publications();
            shell.press_key(KeyCode::F2)?;
            assert!(!shell.link().hotkey_equip_panel().pending);
            assert_eq!(dispatched.load(Ordering::Acquire), boundary);
            shell.press_key(KeyCode::F1)?;
            let link = shell.link();
            wait_for(
                || {
                    dispatched.load(Ordering::Acquire) == boundary + 1
                        && published.load(Ordering::Acquire) == reads_after
                        && !link.hotkey_equip_panel().pending
                },
                "hotkey command and publication boundary",
            )?;
            let panel = link.hotkey_equip_panel();
            assert_eq!(panel.outcome, Some(expected));
            assert!(panel.feedback.is_none());
            assert!(panel_custody_matches(link, &inventory, containers.as_ref()));
            verify_publications(
                link.take_i17c_publications(),
                Some(before),
                before_containers,
                &inventory,
                containers.as_ref(),
            )
            .map_err(|error| format!("command {}: {error}", receipt.command_id))?;
        }
        assert!(drained.load(Ordering::Acquire));
    }
    assert_ne!(receipts[0].session, receipts[3].session);
    Ok(())
}

fn wait_for(
    mut condition: impl FnMut() -> bool,
    context: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !condition() {
        if std::time::Instant::now() >= deadline {
            return Err(format!("I17c replay timed out at {context}").into());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

fn verify_publications(
    publications: Vec<I17cPublication>,
    mut inventory: Option<item_view::CharacterInventory>,
    mut containers: Option<container_tree::ContainerViews>,
    expected_inventory: &item_view::CharacterInventory,
    expected_containers: Option<&container_tree::ContainerViews>,
) -> Result<(), &'static str> {
    for publication in publications {
        match publication {
            I17cPublication::Inventory(value) => {
                if value != inventory && value.as_ref() != Some(expected_inventory) {
                    return Err("unexpected inventory publication");
                }
                inventory = value;
            }
            I17cPublication::Containers(value) => {
                if value != containers && value.as_ref() != expected_containers {
                    return Err("unexpected container publication");
                }
                containers = value;
            }
        }
    }
    if inventory.as_ref() != Some(expected_inventory) || containers.as_ref() != expected_containers
    {
        return Err("missing expected inventory or container publication");
    }
    Ok(())
}

#[test]
fn rejects_a_wrong_panel_publication_even_if_a_later_frame_corrects_it() {
    let inventory = item_view::CharacterInventory::default();
    let publications = vec![
        I17cPublication::Containers(Some(container_tree::ContainerViews::default())),
        I17cPublication::Containers(None),
    ];
    assert_eq!(
        verify_publications(
            publications,
            Some(inventory.clone()),
            None,
            &inventory,
            None
        ),
        Err("unexpected container publication"),
    );
}
