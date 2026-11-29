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
#[test]
fn i18a_replays_live_browse_and_pickup() -> Result<(), String> {
    std::thread::Builder::new().stack_size(64 << 20)
        .spawn(|| replay_captured_browse().map_err(|error| error.to_string()))
        .map_err(|error| error.to_string())?
        .join().map_err(|_| "Browse replay task panicked".to_owned())?
}

#[cfg(feature = "bevy-shell")]
fn replay_captured_browse() -> Result<(), Box<dyn std::error::Error>> {
    use crate::bevy_shell::{
        rendered_browse_pickup, rendered_inventory, verify_rendered_browse_refresh,
    };
    use crate::bevy_shell::gameplay_dialogs::party_tests::{
        BrowseContextReplay, browse_context_payload_at,
    };
    use crate::combat_input::PlayCommand;
    use crate::play::{
        feature_0004_item_view_move::protocol::send_item_move,
        feature_0230_browse_field::protocol::send_browse_open,
        session_initialize::initialize_admission, session_stepper::publish,
    };
    use oteryn_protocol_oteryn::{
        MessageType, browse_field, decode_wire_envelope, item_view, world_spatial,
    };
    use oteryn_session::test_support::replay_production_path;
    use sha2::{Digest, Sha256};
    use std::{io::Read, time::Duration};

    let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    let bytes = std::fs::read(std::path::Path::new(&root).join("i18a-browse.bin"))?;
    let expected_digest = std::env::var("OTERYN_I18A_CAPTURE_SHA256")?;
    let digest = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if digest != expected_digest {
        return Err("I18a capture differs from the live row evidence".into());
    }
    let mut capture = bytes.as_slice();
    fn read<const N: usize>(from: &mut &[u8]) -> std::io::Result<[u8; N]> {
        let mut bytes = [0; N];
        from.read_exact(&mut bytes)?;
        Ok(bytes)
    }
    let character_id = oteryn_session::CharacterId::decode(&read::<16>(&mut capture)?)?;
    let open_id = u64::from_be_bytes(read(&mut capture)?);
    let pickup_id = u64::from_be_bytes(read(&mut capture)?);
    let count = u16::from_be_bytes(read(&mut capture)?);
    let capabilities = (0..count)
        .map(|_| read(&mut capture).map(u32::from_be_bytes))
        .collect::<std::io::Result<Vec<_>>>()?;
    let size = u32::from_be_bytes(read(&mut capture)?);
    let (sent, server_wire) = capture.split_at_checked(size as usize).ok_or("truncated capture")?;
    let mut remaining = sent;
    let mut commands = Vec::new();
    while !remaining.is_empty() {
        let len = u32::from_be_bytes(read(&mut remaining)?);
        let (body, rest) = remaining.split_at_checked(len as usize).ok_or("truncated client frame")?;
        remaining = rest;
        let frame = decode_wire_envelope(body)?;
        if frame.message_type() == MessageType::ClientCommand {
            commands.push(frame.client_command(frame.connection_generation())?);
        }
    }
    let open = commands.iter().position(|cmd| cmd.command_id == open_id)
        .ok_or("missing captured Browse Open")?;
    let pickup = commands.iter().position(|cmd| cmd.command_id == pickup_id)
        .ok_or("missing captured pickup")?;
    if open >= pickup || pickup + 1 != commands.len()
        || commands[open].command_type != browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT
        || commands[pickup].command_type != item_view::COMMAND_TYPE_ITEM_MOVE_INTENT
    {
        return Err("unexpected captured Browse command order".into());
    }
    let browse_field::BrowseFieldIntent::Open { position } =
        browse_field::decode_browse_field_intent(commands[open].payload)
            .map_err(|error| format!("{error:?}"))?
    else {
        return Err("captured request was not Browse Open".into());
    };
    let admission = oteryn_session::Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id,
        admission_material: b"offline replay",
        client_build_id: "oteryn-dev-client/world-qualification",
        supported_capabilities: &capabilities,
        deadline: Duration::from_secs(2),
    };
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(
        replay_production_path(server_wire, sent, admission, async |session| {
            let drop_tile = session.world_spatial().actor_position;
            assert_eq!((position.x, position.y, position.floor), (drop_tile.x, drop_tile.y, drop_tile.floor));

            for cmd in &commands[..open] {
                if cmd.command_type == browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT {
                    session.gated_command(230, cmd.command_type, cmd.payload).await?;
                } else if cmd.command_type == world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT {
                    let direction = world_spatial::decode_step_intent_profile(cmd.payload, true)
                        .map_err(|error| format!("{error:?}"))?;
                    session.step(direction).await?;
                } else {
                    return Err(format!("unexpected replay setup command {}", cmd.command_type).into());
                }
            }
            let BrowseContextReplay { command, link, commands: mut receiver, outbox } =
                browse_context_payload_at(position.x, position.y, position.floor, session.world_spatial().actor_position)?;
            initialize_admission(session, &outbox)?;
            let mut held = Vec::new();
            let response = send_browse_open(session, &outbox, &command).await?;
            assert_eq!(response.command_id, open_id);
            for cmd in &commands[open + 1..pickup] {
                assert_eq!(cmd.command_type, browse_field::COMMAND_TYPE_BROWSE_FIELD_INTENT);
                session.gated_command(230, cmd.command_type, cmd.payload).await?;
            }
            publish(session, &outbox, &mut held);
            let panel = link.browse_field_panel();
            let [field] = panel.views.views.as_slice() else {
                return Err("expected one native Browse view".into());
            };
            assert_eq!(field.browse.ok_or("missing Browse page")?.position, position);
            let [entry, remaining] = field.entries.as_slice() else {
                return Err("expected two live dropped stacks".into());
            };
            let mut app = rendered_inventory(link)?;
            rendered_browse_pickup(&mut app, field, *entry)?;
            let PlayCommand::MoveItem(request) = receiver.try_recv().map_err(|error| format!("rendered pickup command: {error}"))? else {
                return Err("rendered drag did not submit item pickup".into());
            };
            assert_eq!(request.source, entry.handle);
            assert_eq!(request.destination, item_view::ItemMoveDestination::MainBackpack);
            assert_eq!(request.count, None);
            assert!(receiver.try_recv().is_err(), "one drag must send exactly one command");
            let response = send_item_move(session, &outbox, request).await?.ok_or("missing pickup reply")?;
            assert_eq!(response.outcome, item_view::ItemMoveOutcome::Moved);
            session.service_liveness(Duration::from_millis(50)).await?;
            publish(session, &outbox, &mut held);
            let views = session.container_views().ok_or("missing native container views")?;
            let [after] = views.views.as_slice() else {
                return Err("expected one refreshed Browse view".into());
            };
            assert_eq!(after.view_id, field.view_id);
            assert_eq!(after.container_handle, field.container_handle);
            assert_eq!(after.entries.as_slice(), std::slice::from_ref(remaining));
            app.update();
            verify_rendered_browse_refresh(&mut app, after)?;
            Ok(())
        }),
    )
}
