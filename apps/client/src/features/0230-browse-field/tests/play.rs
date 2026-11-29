use crate::play::play_channel;
#[test]
fn browse_field_panel_opens_and_sends() {
    let (link, mut rx, outbox) = play_channel();
    outbox.browse_field_initialize(true);
    link.browse_field_request(vec![]);
    assert!(matches!(
        rx.try_recv(),
        Ok(crate::combat_input::PlayCommand::ServerMechanic(_))
    ));
}

#[test]
fn browse_field_native_moves_use_session_item_commands() {
    use oteryn_session::{ItemHandle, ItemMoveDestination};
    let (link, mut rx, outbox) = play_channel();
    outbox.browse_field_initialize(true);
    let Some(source) = ItemHandle::new(7) else {
        return;
    };
    link.browse_field_move(source, ItemMoveDestination::MainBackpack);
    assert!(
        matches!(rx.try_recv(), Ok(crate::combat_input::PlayCommand::BrowseFieldMove(intent)) if intent.source == source)
    );
}

#[test]
fn browse_field_up_keeps_the_ground_container_view_id() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut rx, outbox) = play_channel();
    outbox.browse_field_initialize(true);
    link.browse_field_up(3);
    let command = rx.try_recv()?;
    let crate::combat_input::PlayCommand::ServerMechanic(command) = command else {
        return Err("missing container command".into());
    };
    assert_eq!((command.capability, command.command_type), (14, 21));
    assert_eq!(
        oteryn_session::container_tree::decode_container_view_intent(&command.payload)
            .map_err(|e| format!("{e:?}"))?,
        oteryn_session::container_tree::ContainerViewIntent::Up { view_id: 3 }
    );
    Ok(())
}

#[test]
fn browse_field_selects_the_first_visible_server_window() {
    let (link, _, outbox) = play_channel();
    outbox.browse_field_initialize(true);
    outbox.push(vec![oteryn_session::SessionEvent::ContainerViews(
        oteryn_session::AppliedDelta {
            server_sequence: 41,
            base_revision: 1,
            new_revision: 2,
            value: oteryn_session::container_tree::ContainerViews {
                views: vec![oteryn_session::container_tree::ContainerView {
                    view_id: 3,
                    container_handle: oteryn_session::ItemHandle::MIN,
                    parent_handle: None,
                    capacity: 30,
                    entries: vec![],
                    browse: Some(oteryn_session::browse_field::BrowseFieldPage {
                        position: oteryn_session::item_view::WorldTilePosition {
                            x: 100,
                            y: 200,
                            floor: 0,
                        },
                        index: 0,
                        total: 0,
                    }),
                }],
            },
        },
    )]);
    assert_eq!(link.browse_field_panel().view_id, 3);
}

#[path = "../native.rs"]
mod native;

#[test]
fn browse_field_native_controls_and_results() {
    use oteryn_client_runtime::cui3::browse_field::{
        BrowseFieldIntent, decode_browse_field_intent,
    };
    use oteryn_client_runtime::cui3::item_view::WorldTilePosition;
    use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
    use oteryn_client_ui::browse_field::{BrowseFieldPanel, apply_result};
    let mut p = BrowseFieldPanel {
        selected: true,
        ..Default::default()
    };
    assert!(native::submit(&mut p, false, ["bad", "200", "7", "0", "0"]).is_none());
    assert!(!p.pending);
    let command = native::submit(&mut p, false, ["100", "200", "7", "0", "0"]);
    assert!(
        matches!(command, Some(c) if c.capability == 230 && c.command_type == 440 && decode_browse_field_intent(&c.payload) == Ok(BrowseFieldIntent::Open { position: WorldTilePosition { x: 100, y: 200, floor: 7 } }))
    );
    assert!(!native::enabled(&p));
    assert!(native::result_text(&p).contains("Waiting"));
    assert!(native::submit(&mut p, true, ["", "", "", "1", "30"]).is_none());
    apply_result(
        &mut p,
        &ServerMechanicResponse {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: vec![8, 1],
        },
    );
    assert!(native::enabled(&p));
    assert!(native::result_text(&p).contains("Opened"));
    let command = native::submit(&mut p, true, ["", "", "", "1", "30"]);
    assert!(
        matches!(command, Some(c) if decode_browse_field_intent(&c.payload) == Ok(BrowseFieldIntent::Seek { view_id: 1, index: 30 }))
    );
    apply_result(
        &mut p,
        &ServerMechanicResponse {
            command_id: 2,
            status: CommandStatus::Rejected,
            server_sequence: 2,
            payload: vec![],
        },
    );
    assert!(native::enabled(&p));
    assert!(native::result_text(&p).contains("refused"));
    p.selected = false;
    assert!(!native::enabled(&p));
}

#[test]
fn browse_field_native_item_controls_preserve_move_and_up_routes()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{ItemEntry, ItemHandle, ItemMoveDestination};
    let (link, _, outbox) = play_channel();
    outbox.browse_field_initialize(true);
    let position = oteryn_session::item_view::WorldTilePosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let item = ItemEntry {
        appearance_id: 0,
        handle: ItemHandle::MIN,
        item_definition_ref: 42.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    let mut panel = link.browse_field_panel();
    panel
        .views
        .views
        .push(oteryn_session::container_tree::ContainerView {
            view_id: 3,
            container_handle: 50.try_into()?,
            parent_handle: None,
            capacity: 30,
            entries: vec![item],
            browse: Some(oteryn_session::browse_field::BrowseFieldPage {
                position,
                index: 0,
                total: 1,
            }),
        });
    panel.view_id = 3;
    panel.inventory.entries.push(ItemEntry {
        handle: 2.try_into()?,
        ..item
    });
    let command = native::item_command(&mut panel, 105, "0", "0");
    assert!(
        matches!(command,Some(crate::combat_input::PlayCommand::BrowseFieldMove(intent)) if intent.source==item.handle && intent.destination==ItemMoveDestination::MainBackpack)
    );
    assert!(panel.pending);
    panel.pending = false;
    let command = native::item_command(&mut panel, 106, "0", "0");
    assert!(
        matches!(command,Some(crate::combat_input::PlayCommand::BrowseFieldMove(intent)) if intent.source.get()==2 && intent.destination==ItemMoveDestination::Ground(position))
    );
    panel.pending = false;
    let command = native::item_command(&mut panel, 108, "invalid", "invalid");
    let Some(crate::combat_input::PlayCommand::ServerMechanic(command)) = command else {
        return Err("missing Up command".into());
    };
    assert_eq!((command.capability, command.command_type), (14, 21));
    assert_eq!(
        oteryn_session::container_tree::decode_container_view_intent(&command.payload),
        Ok(oteryn_session::container_tree::ContainerViewIntent::Up { view_id: 3 })
    );
    panel.pending = false;
    let command = native::item_command(&mut panel, 109, "0", "0");
    assert!(
        matches!(command, Some(crate::combat_input::PlayCommand::WorldContext(command)) if command.target == oteryn_client_runtime::world_interaction::Target::Item(item.handle) && command.action == oteryn_client_runtime::world_interaction::Action::Use)
    );
    assert!(!panel.pending);
    assert!(native::item_command(&mut panel, 105, "invalid", "0").is_none());
    assert!(!panel.pending);
    Ok(())
}

#[test]
fn browse_panel_accepts_negotiated_house_views_and_keeps_legacy_bound()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::container_tree::{
        ContainerView, ContainerViews, encode_container_views_with_appearances,
    };
    let views = ContainerViews {
        views: vec![ContainerView {
            view_id: 0,
            container_handle: 1_u64.try_into()?,
            parent_handle: None,
            capacity: 25,
            entries: (2_u64..=26)
                .map(|id| {
                    Ok(oteryn_session::ItemEntry {
                        appearance_id: 2854,
                        handle: id.try_into()?,
                        item_definition_ref: 2854_u32.try_into()?,
                        count: 1_u32.try_into()?,
                        sub_type: 0,
                    })
                })
                .collect::<Result<_, Box<dyn std::error::Error>>>()?,
            browse: None,
        }],
    };
    let bytes = encode_container_views_with_appearances(&views, true, true, true)
        .map_err(|e| format!("{e:?}"))?;
    for selected in [false, true] {
        let (link, _, outbox) = play_channel();
        outbox.container_initialize_with_house_capacity(None, selected);
        outbox.browse_field_initialize(true);
        outbox.browse_field_views(&bytes, true);
        let panel = link.browse_field_panel();
        if selected {
            assert_eq!(panel.views, views);
            assert!(panel.feedback.is_none());
        } else {
            assert!(panel.views.views.is_empty());
            assert_eq!(panel.feedback.as_deref(), Some("Invalid container view"));
        }
    }
    Ok(())
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub(crate) fn bevy_browse_field_supported(&self) {
        crate::play::mailbox::lock(&self.0).browse_field.selected = true;
    }
    /// Applies a server reply through the production browse-field reducer.
    pub(crate) fn bevy_browse_field_result(
        &self,
        response: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        self.browse_field_result(response);
    }
}

#[cfg(feature = "bevy-shell")]
struct CapturedBrowseExchange {
    open: Option<oteryn_client_runtime::server_mechanic::ServerMechanicResponse>,
    open_payload: Vec<u8>,
    pickup: Option<oteryn_client_runtime::inventory::MoveResponse>,
    pickup_intent: oteryn_session::item_view::ItemMoveIntent,
    opened: Option<oteryn_session::SessionEvent>,
    refreshed: Option<oteryn_session::SessionEvent>,
    events: Vec<oteryn_session::SessionEvent>,
}

#[cfg(feature = "bevy-shell")]
impl crate::play::Stepper for CapturedBrowseExchange {
    fn server_mechanic_selected(&self, capability: u32) -> bool {
        capability == 230
    }

    async fn server_mechanic(
        &mut self,
        command: &oteryn_client_runtime::server_mechanic::ServerMechanicCommand,
    ) -> Result<oteryn_client_runtime::server_mechanic::ServerMechanicResponse, oteryn_session::SessionError> {
        assert_eq!(command.payload, self.open_payload);
        self.events.extend(self.opened.take());
        self.open.take().ok_or(oteryn_session::SessionError::SessionUnusable)
    }

    async fn move_item(
        &mut self,
        request: oteryn_client_runtime::inventory::MoveRequest,
    ) -> Result<Option<oteryn_client_runtime::inventory::MoveResponse>, oteryn_session::SessionError> {
        assert_eq!(request.source, self.pickup_intent.source);
        assert_eq!(request.destination, self.pickup_intent.destination);
        assert_eq!(request.count, None);
        self.events.extend(self.refreshed.take());
        Ok(Some(self.pickup.take().ok_or(oteryn_session::SessionError::SessionUnusable)?))
    }

    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        std::mem::take(&mut self.events)
    }

    async fn serve(&mut self, duration: std::time::Duration) -> Result<(), oteryn_session::SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }

    async fn step(&mut self, _: oteryn_session::StepDirection) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn combat(&mut self, _: crate::combat_input::CombatCommand) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }

    async fn logout(&mut self) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
}

#[cfg(feature = "bevy-shell")]
#[test]
fn i18a_replays_live_browse_and_pickup() -> Result<(), String> {
    std::thread::Builder::new().stack_size(64 << 20)
        .spawn(|| replay_captured_browse().map_err(|error| error.to_string()))
        .map_err(|error| error.to_string())?
        .join().map_err(|_| "Browse replay task panicked".to_owned())?
}

#[cfg(feature = "bevy-shell")]
fn replay_captured_browse() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::server_mechanic::ServerMechanicResponse;
    use oteryn_protocol_oteryn::{
        CommandStatus, MessageType, browse_field, container_tree, decode_command_result,
        decode_state_delta, decode_wire_envelope, item_view, refusal_detail,
    };
    use std::io::Read;

    // The node-boot gate requires the file before it invokes this replay.
    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    let bytes = std::fs::read(std::path::Path::new(&root).join("i18a-browse.bin"))?;
    let mut capture = bytes.as_slice();
    let mut id = [0; 8];
    capture.read_exact(&mut id)?;
    let open_id = u64::from_be_bytes(id);
    capture.read_exact(&mut id)?;
    let pickup_id = u64::from_be_bytes(id);
    let mut flags = [0; 6];
    capture.read_exact(&mut flags)?;
    let selection = item_view::ItemMoveSelection {
        equip_drop: flags[0] == 1,
        container_tree: flags[1] == 1,
        world_interaction: flags[2] == 1,
        manual_sort: flags[3] == 1,
    };
    fn packet<'a>(stream: &mut &'a [u8]) -> Result<&'a [u8], Box<dyn std::error::Error>> {
        let mut length = [0; 4];
        stream.read_exact(&mut length)?;
        let length = u32::from_be_bytes(length) as usize;
        let (bytes, rest) = stream
            .split_at_checked(length)
            .ok_or("truncated I18a frame")?;
        *stream = rest;
        Ok(bytes)
    }
    let mut sent = packet(&mut capture)?;
    let mut requests = Vec::new();
    let mut generation = None;
    while !sent.is_empty() {
        let frame = decode_wire_envelope(packet(&mut sent)?)?;
        if frame.message_type() == MessageType::ClientCommand {
            let command =
                frame.client_command(*generation.get_or_insert(frame.connection_generation()))?;
            if command.command_id == open_id || command.command_id == pickup_id {
                requests.push(command);
            }
        }
    }
    let [open_request, pickup_request] = requests.as_slice() else {
        return Err("expected exactly one captured open and pickup request".into());
    };
    assert_eq!(
        (open_request.command_id, pickup_request.command_id),
        (open_id, pickup_id)
    );
    assert_eq!(
        open_request.command_type,
        browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT
    );
    assert_eq!(
        pickup_request.command_type,
        item_view::COMMAND_TYPE_ITEM_MOVE_INTENT
    );
    let mut replies = Vec::new();
    let mut views = Vec::new();
    while !capture.is_empty() {
        let frame = decode_wire_envelope(packet(&mut capture)?)?;
        assert_eq!(Some(frame.connection_generation()), generation);
        frame.validate(oteryn_protocol_oteryn::Direction::ServerToClient, true)?;
        match frame.message_type() {
            MessageType::CommandResult => {
                let reply = decode_command_result(frame.payload())?;
                if reply.command_id == open_id || reply.command_id == pickup_id {
                    replies.push((frame.server_sequence(), reply));
                }
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(frame.payload())?;
                if delta.domain_id == container_tree::STATE_DOMAIN_CONTAINER_VIEWS {
                    assert_eq!(
                        delta.delta_type,
                        container_tree::DELTA_TYPE_CONTAINER_VIEWS_V1
                    );
                    views.push((frame.server_sequence(), delta));
                }
            }
            _ => {}
        }
    }
    let [(opened_at, open), (moved_at, pickup)] = replies.as_slice() else {
        return Err("expected one live reply per asserted request".into());
    };
    let [(view_at, view), (empty_at, empty)] = views.as_slice() else {
        return Err("expected one open view and one pickup refresh".into());
    };
    assert_eq!((open.command_id, pickup.command_id), (open_id, pickup_id));
    assert!(opened_at < view_at && view_at < moved_at && moved_at < empty_at);
    assert_eq!(view.new_revision, empty.base_revision);
    assert_eq!(open.status, CommandStatus::Accepted);
    assert_eq!(pickup.status, CommandStatus::Accepted);
    assert_eq!(
        container_tree::decode_container_view_result(open.payload)
            .map_err(|error| format!("{error:?}"))?,
        container_tree::ContainerViewOutcome::Opened
    );

    let decoded = container_tree::decode_container_views_with_appearances(
        view.payload,
        true,
        false,
        flags[5] == 1,
    )
    .map_err(|error| format!("{error:?}"))?;
    let [field] = decoded.views.as_slice() else {
        return Err("expected exactly one captured Browse Field".into());
    };
    let browse_field::BrowseFieldIntent::Open { position } =
        browse_field::decode_browse_field_intent(open_request.payload)
            .map_err(|error| format!("{error:?}"))?
    else {
        return Err("captured request was not Browse Open".into());
    };
    use crate::bevy_shell::gameplay_dialogs::party_tests::{BrowseContextReplay, browse_context_payload};
    let BrowseContextReplay { command, link, mut commands, outbox } = browse_context_payload(
        position.x,
        position.y,
        position.floor,
    )?;
    assert_eq!(
        field.browse.ok_or("missing captured page")?.position,
        position
    );
    assert_eq!(command.payload, open_request.payload);
    let live_move = item_view::decode_item_move_intent_for(pickup_request.payload, selection)
        .map_err(|error| format!("{error:?}"))?;
    assert!(link.browse_field_panel().pending);
    let [entry, remaining] = field.entries.as_slice() else {
        return Err("expected two live dropped stacks".into());
    };
    let (payload, detail) = if flags[4] == 1 {
        refusal_detail::split_refusal_detail(pickup.payload)
            .map_err(|error| format!("{error:?}"))?
    } else {
        (pickup.payload, None)
    };
    let outcome = item_view::decode_item_move_result_for(payload, selection)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(outcome, item_view::ItemMoveOutcome::Moved);
    assert!(detail.is_none());
    let refresh = container_tree::decode_container_views_with_appearances(
        empty.payload, true, false, flags[5] == 1,
    ).map_err(|error| format!("{error:?}"))?;
    let replay = CapturedBrowseExchange {
        open: Some(ServerMechanicResponse {
            command_id: open_id,
            status: open.status,
            server_sequence: *opened_at,
            payload: open.payload.to_vec(),
        }),
        open_payload: open_request.payload.to_vec(),
        pickup: Some(oteryn_client_runtime::inventory::MoveResponse { outcome, detail }),
        pickup_intent: live_move,
        opened: Some(oteryn_session::SessionEvent::ContainerViews(oteryn_session::AppliedDelta {
            server_sequence: *view_at,
            base_revision: view.base_revision,
            new_revision: view.new_revision,
            value: decoded.clone(),
        })),
        refreshed: Some(oteryn_session::SessionEvent::ContainerViews(oteryn_session::AppliedDelta {
            server_sequence: *empty_at,
            base_revision: empty.base_revision,
            new_revision: empty.new_revision,
            value: refresh.clone(),
        })),
        events: Vec::new(),
    };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async {
        let (send, receive) = tokio::sync::mpsc::unbounded_channel();
        send.send(crate::combat_input::PlayCommand::ServerMechanic(command))?;
        let task = tokio::spawn(crate::play::run_session(replay, receive, outbox));
        let result = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while link.browse_field_panel().views != decoded {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            let mut panel = link.browse_field_panel();
            assert!(matches!(native::item_command(&mut panel, 105, "0", "0"),
                Some(crate::combat_input::PlayCommand::BrowseFieldMove(intent))
                    if intent == live_move && intent.source == entry.handle
                        && intent.destination == item_view::ItemMoveDestination::MainBackpack));
            link.browse_field_move(entry.handle, item_view::ItemMoveDestination::MainBackpack);
            let pickup_command = commands.recv().await.ok_or("missing shipped pickup command")?;
            assert!(matches!(&pickup_command,
                crate::combat_input::PlayCommand::BrowseFieldMove(intent) if *intent == live_move));
            send.send(pickup_command)?;
            while link.browse_field_panel().views != refresh {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        }).await;
        task.abort();
        result.map_err(|_| "production session loop did not deliver captured Browse views")?
    })?;
    let panel = link.browse_field_panel();
    let [after] = panel.views.views.as_slice() else {
        return Err("expected the refreshed Browse Field".into());
    };
    assert_eq!(after.view_id, field.view_id);
    assert_eq!(after.container_handle, field.container_handle);
    assert_eq!(
        after.browse.ok_or("missing refreshed page")?.position,
        position
    );
    assert_eq!(after.browse.ok_or("missing refreshed page")?.total, 1);
    assert_eq!(after.entries.as_slice(), std::slice::from_ref(remaining));
    assert!(!panel.pending);
    Ok(())
}
