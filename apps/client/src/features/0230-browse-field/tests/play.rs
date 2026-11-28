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
        rx.try_recv().ok().and_then(|marker| outbox.fixture_item_move(&marker)).is_some_and(|intent| intent.source == source)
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
        matches!(command,Some(native::ItemAction::Move(intent)) if intent.source==item.handle && intent.destination==ItemMoveDestination::MainBackpack)
    );
    assert!(panel.pending);
    panel.pending = false;
    let command = native::item_command(&mut panel, 106, "0", "0");
    assert!(
        matches!(command,Some(native::ItemAction::Move(intent)) if intent.source.get()==2 && intent.destination==ItemMoveDestination::Ground(position))
    );
    panel.pending = false;
    let command = native::item_command(&mut panel, 108, "invalid", "invalid");
    let Some(native::ItemAction::Command(crate::combat_input::PlayCommand::ServerMechanic(command))) = command else {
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
        matches!(command, Some(native::ItemAction::Command(crate::combat_input::PlayCommand::WorldContext(command))) if command.target == oteryn_client_runtime::world_interaction::Target::Item(item.handle) && command.action == oteryn_client_runtime::world_interaction::Action::Use)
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

    pub(crate) fn bevy_browse_field_moved(&self) {
        self.browse_field_moved(Some(oteryn_client_runtime::inventory::MoveResponse {
            outcome: oteryn_session::ItemMoveOutcome::Moved,
            detail: None,
        }));
    }
}

#[test]
#[ignore = "requires fresh I18b.full capture from a live qualification run"]
fn i18b_live_browse_field_replay() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::ItemMoveDestination;

    let root = std::path::PathBuf::from(
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("capture directory required")?,
    );
    let run = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("capture run name")?;
    let (link, _, outbox) = play_channel();
    outbox.browse_field_initialize(true);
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
        let sequence = sequence.parse::<u64>()?;
        let revision = revision.parse::<u64>()?;
        let view = view.parse::<u8>()?;
        let rope = rope.parse::<u32>()?;
        assert!(matches!(house, "0" | "1") && matches!(appearances, "0" | "1"));
        let identity = (
            session.to_owned(),
            view,
            rope,
            house == "1",
            appearances == "1",
        );
        if let Some((old_identity, old_sequence, old_revision)) = &prior {
            assert_eq!(&identity, old_identity);
            assert!(sequence > *old_sequence && revision > *old_revision);
        } else {
            assert!(!session.is_empty() && sequence > 0 && revision > 0);
            outbox.container_initialize_with_house_capacity(None, identity.3);
        }
        outbox.browse_field_views(&bytes[end + 1..], identity.4);
        let mut panel = link.browse_field_panel();
        assert!(panel.feedback.is_none());
        let field = panel
            .views
            .views
            .iter()
            .find(|field| field.view_id == view && field.browse.is_some())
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
        if let Some(row) = row {
            let handle = field.entries[row].handle;
            panel.view_id = view;
            let command = native::item_command(&mut panel, 105, &row.to_string(), "");
            assert!(
                matches!(command, Some(crate::combat_input::PlayCommand::BrowseFieldMove(intent))
                if intent.source == handle && intent.destination == ItemMoveDestination::MainBackpack)
            );
        }
        prior = Some((identity, sequence, revision));
    }
    println!("I18B_CLIENT_REPLAY PASS run={run} phases=3");
    Ok(())
}

#[path = "feedback.rs"]
mod feedback;
