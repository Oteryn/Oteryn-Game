use super::*;

pub(super) type ReplayError = Box<dyn std::error::Error>;

#[derive(Clone, Copy)]
enum ReplayFault {
    None,
    MissingUpdate,
    MissingPickup,
    MissingDragStart,
    StaleRopeSlot,
}

struct BrowseReplayPeer {
    events: tokio::sync::mpsc::UnboundedReceiver<oteryn_session::SessionEvent>,
    moves: tokio::sync::mpsc::UnboundedSender<oteryn_client_runtime::inventory::MoveRequest>,
    pending: Vec<oteryn_session::SessionEvent>,
    fault: ReplayFault,
    inventory: CharacterInventory,
    capture: super::i18b_wire::Capture,
}

impl crate::play::Stepper for BrowseReplayPeer {
    fn server_mechanic_selected(&self, capability: u32) -> bool {
        capability == 230
    }

    fn inventory(&self) -> Option<CharacterInventory> {
        Some(self.inventory.clone())
    }

    fn equipment_selected(&self) -> bool {
        true
    }

    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        std::mem::take(&mut self.pending)
    }

    async fn serve(
        &mut self,
        duration: std::time::Duration,
    ) -> Result<(), oteryn_session::SessionError> {
        match tokio::time::timeout(duration, self.events.recv()).await {
            Ok(Some(event)) if !matches!(self.fault, ReplayFault::MissingUpdate) => {
                self.pending.push(event)
            }
            Ok(None) => return Err(oteryn_session::SessionError::SessionUnusable),
            _ => {}
        }
        Ok(())
    }

    async fn move_item(
        &mut self,
        request: oteryn_client_runtime::inventory::MoveRequest,
    ) -> Result<Option<oteryn_client_runtime::inventory::MoveResponse>, oteryn_session::SessionError>
    {
        if matches!(self.fault, ReplayFault::MissingPickup) {
            return Ok(None);
        }
        self.capture.allow_pickup()?;
        let result =
            oteryn_client_runtime::inventory::send(&mut self.capture.session, request).await?;
        if !result.is_some_and(|reply| reply.outcome == oteryn_session::ItemMoveOutcome::Moved) {
            return Err(oteryn_session::SessionError::Io(std::io::Error::other(
                "captured pickup did not move the rope",
            )));
        }
        self.capture
            .session
            .service_liveness(std::time::Duration::from_millis(20))
            .await?;
        self.capture.verify_complete()?;
        self.pending.extend(self.capture.session.take_events());
        self.moves
            .send(request)
            .map_err(|_| oteryn_session::SessionError::SessionUnusable)?;
        Ok(result)
    }

    async fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
}

async fn delivered_browse_panel(
    link: &crate::play::PlayLink,
    expected: &oteryn_session::container_tree::ContainerViews,
    timeout: std::time::Duration,
) -> Result<oteryn_client_ui::browse_field::BrowseFieldPanel, ReplayError> {
    tokio::time::timeout(timeout, async {
        loop {
            let panel = link.browse_field_panel();
            if panel.selected && &panel.views == expected {
                return panel;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .map_err(|_| "I18b captured delta missing from the production mailbox".into())
}

async fn dispatched_browse_pickup(
    moves: &mut tokio::sync::mpsc::UnboundedReceiver<oteryn_client_runtime::inventory::MoveRequest>,
    timeout: std::time::Duration,
) -> Result<oteryn_client_runtime::inventory::MoveRequest, ReplayError> {
    tokio::time::timeout(timeout, moves.recv())
        .await
        .map_err(|_| "I18b pickup missing from production session dispatch")?
        .ok_or_else(|| "I18b pickup missing from production session dispatch".into())
}

#[test]
#[ignore = "requires fresh I18b.full capture from a live qualification run"]
fn i18b_live_browse_field_replay() -> Result<(), ReplayError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(replay_live_browse_field(
            ReplayFault::None,
            std::time::Duration::from_secs(2),
        ))
}

#[test]
#[ignore = "requires a live I18b capture to test replay rejection"]
fn i18b_replay_rejects_missing_delivery_and_dispatch() -> Result<(), ReplayError> {
    use std::time::Duration;

    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            for (fault, message) in [
                (
                    ReplayFault::MissingUpdate,
                    "I18b captured delta missing from the production mailbox",
                ),
                (
                    ReplayFault::MissingDragStart,
                    "I18b pickup missing from production session dispatch",
                ),
                (
                    ReplayFault::MissingPickup,
                    "I18b pickup missing from production session dispatch",
                ),
                (
                    ReplayFault::StaleRopeSlot,
                    "Bevy browse rope slot did not match after-pickup",
                ),
            ] {
                let result = replay_live_browse_field(fault, Duration::from_secs(2)).await;
                assert_eq!(
                    result.err().map(|error| error.to_string()).as_deref(),
                    Some(message)
                );
            }
            Ok(())
        })
}

async fn replay_live_browse_field(
    fault: ReplayFault,
    timeout: std::time::Duration,
) -> Result<(), ReplayError> {
    use oteryn_session::container_tree;

    let root = std::path::PathBuf::from(
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("capture directory required")?,
    );
    let run = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("capture run name")?;
    let inventory_capture = std::fs::read(root.join("i18b-drag-inventory.bin"))?;
    let inventory_end = inventory_capture
        .iter()
        .position(|&byte| byte == b'\n')
        .ok_or("captured inventory header missing")?;
    let binding = std::str::from_utf8(&inventory_capture[..inventory_end])?;
    let (inventory_binding, boundary) = binding.rsplit_once(' ').ok_or("capture drop boundary")?;
    let character_start = inventory_end + 1;
    let payload_start = character_start + 16;
    let mut capture = super::i18b_wire::Capture::before_pickup(
        &root,
        inventory_capture
            .get(character_start..payload_start)
            .ok_or("captured character ID absent")?,
        boundary.parse()?,
        timeout,
    )
    .await?;
    let inventory =
        oteryn_session::test_support::wire::item_view::decode_character_inventory_with_appearances(
            inventory_capture
                .get(payload_start..)
                .ok_or("captured inventory absent")?,
            capture.session.is_selected(12),
            capture.session.is_selected(
                oteryn_session::test_support::wire::item_view::CAPABILITY_ITEM_APPEARANCE_V1,
            ),
        )
        .map_err(|error| format!("captured drag inventory: {error:?}"))?;
    assert_eq!(capture.session.inventory(), Some(&inventory));
    let admitted_session = capture.session.join_snapshot().game_session_id;
    let mut pre_pickup_events = std::mem::take(&mut capture.published);
    let backpack = inventory
        .main_backpack
        .ok_or("captured main backpack absent")?
        .handle;
    let (link, commands, outbox) = play_channel();
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    crate::bevy_shell::ui::window_layout::test_ui_layout(&mut app, UVec2::new(1280, 900));
    app.add_message::<bevy::winit::RawWinitWindowEvent>()
        .init_non_send::<crate::bevy_shell::input::NativeInput>()
        .init_resource::<crate::bevy_shell::game_ui::viewport::WorldViewport>()
        .init_resource::<InventoryUi>()
        .insert_non_send(host(link)?)
        .add_systems(
            Startup,
            (crate::bevy_shell::ui::setup, super::super::super::setup).chain(),
        )
        .add_systems(
            Update,
            (
                crate::bevy_shell::ui::project_toolbar,
                super::super::super::project,
                crate::bevy_shell::input::route,
                view::project,
            )
                .chain(),
        );
    world_drag::install(&mut app);
    crate::bevy_shell::game_ui::modal::install(&mut app);
    app.add_systems(PostStartup, |mut cameras: Query<&mut Camera>| {
        for mut camera in &mut cameras {
            camera.computed.target_info = Some(bevy::camera::RenderTargetInfo {
                physical_size: UVec2::new(1280, 900),
                scale_factor: 1.,
            });
        }
    });
    app.world_mut().spawn((
        Window {
            resolution: (1280, 900).into(),
            ..default()
        },
        bevy::window::PrimaryWindow,
    ));
    let (events, incoming) = tokio::sync::mpsc::unbounded_channel();
    let (sent, mut moves) = tokio::sync::mpsc::unbounded_channel();
    let runner = tokio::spawn(crate::play::run_session(
        BrowseReplayPeer {
            events: incoming,
            moves: sent,
            pending: Vec::new(),
            fault,
            inventory,
            capture,
        },
        commands,
        outbox,
    ));
    let mut prior = None;
    let mut tile = None;
    for (phase, expected) in [("before-drop", 0), ("after-drop", 1), ("after-pickup", 0)] {
        let bytes = std::fs::read(root.join(format!("i18b-{phase}.bin")))?;
        let end = bytes
            .iter()
            .position(|&byte| byte == b'\n')
            .ok_or("capture header missing")?;
        let fields: Vec<_> = std::str::from_utf8(&bytes[..end])?
            .split_ascii_whitespace()
            .collect();
        let &[
            captured_run,
            session,
            sequence,
            base,
            revision,
            view,
            rope,
            house,
            appearances,
        ] = fields.as_slice()
        else {
            return Err("invalid capture header".into());
        };
        assert_eq!(captured_run, run);
        let session_bytes: String = session.chars().filter(|&ch| ch != '-').collect();
        let admitted_bytes: String = admitted_session
            .as_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(session_bytes, admitted_bytes);
        if phase == "after-drop" {
            assert_eq!(inventory_binding, format!("{run} {session} {sequence}"));
        }
        let sequence = sequence.parse::<u64>()?;
        let base = base.parse::<u64>()?;
        let revision = revision.parse::<u64>()?;
        let view = view.parse::<u8>()?;
        let rope = rope.parse::<u32>()?;
        assert!(matches!(house, "0" | "1") && matches!(appearances, "0" | "1"));
        assert!(revision > base && sequence > 0 && !session.is_empty());
        let identity = (
            session.to_owned(),
            view,
            rope,
            house == "1",
            appearances == "1",
        );
        if let Some((old_identity, old_sequence, old_revision)) = &prior {
            assert_eq!(&identity, old_identity);
            assert!(sequence > *old_sequence);
            assert_eq!(base, *old_revision);
        }
        let value = container_tree::decode_container_views_with_appearances(
            &bytes[end + 1..],
            true,
            identity.3,
            identity.4,
        )
        .map_err(|error| format!("captured container delta: {error:?}"))?;
        if phase != "after-pickup" {
            let index = pre_pickup_events
                .iter()
                .position(|event| {
                    matches!(event, SessionEvent::ContainerViews(delta)
                    if delta.server_sequence == sequence
                        && delta.base_revision == base
                        && delta.new_revision == revision
                        && delta.value == value)
                })
                .ok_or("production decoder did not apply captured browse frame")?;
            events.send(pre_pickup_events.remove(index))?;
        }
        let panel = {
            let owner = app.world().non_send::<HostOwner>();
            let link = &owner
                .play
                .as_ref()
                .ok_or("Bevy replay owner missing play")?
                .link;
            delivered_browse_panel(link, &value, timeout).await?
        };
        assert_eq!(panel.view_id, view);
        let field = panel
            .views
            .views
            .iter()
            .find(|field| field.view_id == view)
            .ok_or("captured browse view missing from the client panel")?;
        let position = field.browse.ok_or("captured tile absent")?.position;
        if let Some(previous) = tile.replace(position) {
            assert_eq!(position, previous);
        }
        let row = field
            .entries
            .iter()
            .position(|entry| entry.item_definition_ref.get() == rope);
        let count: u32 = field
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref.get() == rope)
            .map(|entry| entry.count.get())
            .sum();
        assert_eq!(count, expected);
        if !(phase == "after-pickup" && matches!(fault, ReplayFault::StaleRopeSlot)) {
            app.update();
            app.update();
        }
        let mut slots = app.world_mut().query::<&Slot>();
        let mut rendered: Vec<_> = slots
            .iter(app.world())
            .filter_map(|slot| {
                (slot.location
                    == Location::Container {
                        view: field.view_id,
                        handle: field.container_handle,
                    })
                .then_some(slot.item)
                .flatten()
            })
            .collect();
        rendered.sort_by_key(|item| item.handle);
        let mut expected_entries = field.entries.clone();
        expected_entries.sort_by_key(|item| item.handle);
        if rendered != expected_entries {
            return Err(format!("Bevy browse rope slot did not match {phase}").into());
        }
        let title = format!(
            "Browse Field ({}/{})",
            field.entries.len(),
            field.browse.ok_or("browse page")?.total
        );
        let mut text = app.world_mut().query::<&Text>();
        if !text.iter(app.world()).any(|label| label.0 == title) {
            return Err(format!("native browse title absent after {phase}: {title}").into());
        }
        if let Some(row) = row {
            let handle = field.entries[row].handle;
            drag_to_backpack(&mut app, field, handle, backpack, fault)?;
            assert_eq!(
                dispatched_browse_pickup(&mut moves, timeout).await?,
                oteryn_client_runtime::inventory::MoveRequest {
                    source: handle,
                    destination: ItemMoveDestination::MainBackpack,
                    count: None,
                }
            );
        }
        prior = Some((identity, sequence, revision));
    }
    assert!(moves.try_recv().is_err());
    runner.abort();
    assert!(runner.await.is_err_and(|error| error.is_cancelled()));
    if matches!(fault, ReplayFault::None) {
        println!("I18B_CLIENT_REPLAY PASS run={run} phases=3");
    }
    Ok(())
}

fn drag_to_backpack(
    app: &mut App,
    field: &oteryn_session::container_tree::ContainerView,
    item: oteryn_session::ItemHandle,
    backpack: oteryn_session::ItemHandle,
    fault: ReplayFault,
) -> TestResult {
    use bevy::{
        input::{ButtonState, mouse::MouseButtonInput},
        picking::{hover::HoverMap, pointer::PointerId},
        window::{CursorMoved, WindowEvent},
        winit::RawWinitWindowEvent,
    };

    use winit::{
        dpi::PhysicalPosition,
        event::{DeviceId, ElementState, WindowEvent as RawEvent},
        window::WindowId,
    };

    let mut slots = app.world_mut().query::<(Entity, &Slot)>();
    let source = slots
        .iter(app.world())
        .find_map(|(entity, slot)| {
            (slot.location
                == Location::Container {
                    view: field.view_id,
                    handle: field.container_handle,
                }
                && slot.item.is_some_and(|entry| entry.handle == item))
            .then_some(entity)
        })
        .ok_or("captured browse rope did not project to a Bevy slot")?;
    let target = slots
        .iter(app.world())
        .find_map(|(entity, slot)| {
            (slot.location == Location::Inventory
                && slot.item.is_some_and(|entry| entry.handle == backpack)
                && slot.destination == Some(ItemMoveDestination::MainBackpack))
            .then_some(entity)
        })
        .ok_or("captured backpack did not project to a Bevy drop target")?;
    let owner = app.world().non_send::<HostOwner>();
    let source_slot = *app
        .world()
        .get::<Slot>(source)
        .ok_or("source Slot absent")?;
    let target_slot = *app
        .world()
        .get::<Slot>(target)
        .ok_or("target Slot absent")?;
    assert!(
        source_slot.drag(owner).is_some(),
        "projected browse item cannot be dragged"
    );
    assert!(
        target_slot.current(owner).is_some(),
        "projected backpack is not a current drop target"
    );
    let window = app
        .world_mut()
        .query_filtered::<Entity, With<bevy::window::PrimaryWindow>>()
        .single(app.world())?;
    let center = |entity| {
        let node = app
            .world()
            .get::<ComputedNode>(entity)
            .ok_or("slot layout missing")?;
        if node.size().min_element() <= 0. {
            return Err("slot has empty computed layout");
        }
        Ok(app
            .world()
            .get::<UiGlobalTransform>(entity)
            .ok_or("slot transform missing")?
            .translation)
    };
    let (start, end) = (center(source)?, center(target)?);
    let send_raw = |app: &mut App, event| {
        app.world_mut().write_message(RawWinitWindowEvent {
            window_id: WindowId::dummy(),
            event,
        });
    };
    send_raw(app, RawEvent::Focused(true));
    app.update();
    let move_cursor = |app: &mut App, position: Vec2, delta| {
        send_raw(
            app,
            RawEvent::CursorMoved {
                device_id: DeviceId::dummy(),
                position: PhysicalPosition::new(f64::from(position.x), f64::from(position.y)),
            },
        );
        app.world_mut()
            .write_message(WindowEvent::CursorMoved(CursorMoved {
                window,
                position,
                delta: Some(delta),
            }));
        app.update();
    };
    let button = |app: &mut App, state| {
        send_raw(
            app,
            RawEvent::MouseInput {
                device_id: DeviceId::dummy(),
                state: match state {
                    ButtonState::Pressed => ElementState::Pressed,
                    ButtonState::Released => ElementState::Released,
                },
                button: winit::event::MouseButton::Left,
            },
        );
        app.world_mut()
            .write_message(WindowEvent::MouseButtonInput(MouseButtonInput {
                button: MouseButton::Left,
                state,
                window,
            }));
        app.update();
    };
    move_cursor(app, start, start);
    let hover = app.world().resource::<HoverMap>();
    if hover
        .get(&PointerId::Mouse)
        .is_none_or(|hits| !hits.contains_key(&source))
    {
        return Err(format!("Bevy picking missed browse source at {start:?}: {hover:?}").into());
    }
    if !matches!(fault, ReplayFault::MissingDragStart) {
        button(app, ButtonState::Pressed);
    }
    let drag_offset = 5. * Vec2::X;
    move_cursor(app, start + drag_offset, drag_offset);
    if !matches!(fault, ReplayFault::MissingDragStart) {
        assert_eq!(
            app.world().resource::<InventoryUi>().dragged,
            Some(source_slot),
            "Bevy did not begin the browse drag",
        );
    }
    move_cursor(app, end, end - start - drag_offset);
    let hover = app.world().resource::<HoverMap>();
    if hover
        .get(&PointerId::Mouse)
        .is_none_or(|hits| !hits.contains_key(&target))
    {
        return Err(format!("Bevy picking missed backpack target at {end:?}: {hover:?}").into());
    }
    button(app, ButtonState::Released);
    Ok(())
}
