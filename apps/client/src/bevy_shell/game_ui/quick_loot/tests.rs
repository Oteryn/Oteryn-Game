use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use bevy::{asset::AssetPlugin, input_focus::InputFocus};
use oteryn_client_runtime::server_mechanic::ServerMechanicResponse;
use oteryn_client_ui::quick_loot::{
    QuickLootAction, QuickLootItemResult, QuickLootResult, decode_quick_loot_request,
    encode_quick_loot_result,
};
use oteryn_session::CommandStatus;
type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    Outbox,
);
fn fixture(selected: bool) -> Result<Fixture, Box<dyn std::error::Error>> {
    fixture_with(selected, |_| {})
}
fn fixture_with(
    selected: bool,
    extra: impl FnOnce(&mut App),
) -> Result<Fixture, Box<dyn std::error::Error>> {
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_quick_loot_selected(selected);
    let mut owner = HostOwner::new(None)?;
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = crate::bevy_shell::owner::Phase::Playing;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    extra(&mut app);
    app.update();
    Ok((app, commands, outbox))
}
fn open(app: &mut App) -> TestResult {
    let event = oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(20)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Control)
            .with(oteryn_input_actions::Modifier::Alt),
        repeat: false,
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(&[event], false);
    app.update();
    Ok(())
}
fn control(app: &mut App, kind: Kind) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
        .ok_or("quick loot control absent".into())
}
fn panel(app: &App) -> Result<Panel, Box<dyn std::error::Error>> {
    Ok(app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .discovery_panel()
        .loot)
}
fn destination(category: Option<Category>, fallback: bool) -> Action {
    Action::Destination {
        category,
        recipient: Recipient::MainContainer,
        id: None,
        fallback,
    }
}
fn response(outbox: &Outbox, status: CommandStatus, accepted: bool) -> TestResult {
    outbox.bevy_quick_loot_response(&ServerMechanicResponse {
        command_id: 1,
        server_sequence: 1,
        status,
        payload: encode_quick_loot_result(&QuickLootResult {
            items: vec![QuickLootItemResult {
                item: [7; 16],
                accepted,
            }],
        })
        .map_err(|error| format!("{error:?}"))?,
    });
    Ok(())
}
fn config_response(outbox: &Outbox, status: CommandStatus) -> TestResult {
    outbox.bevy_quick_loot_response(&ServerMechanicResponse {
        command_id: 1,
        server_sequence: 1,
        status,
        payload: encode_quick_loot_result(&QuickLootResult { items: vec![] })
            .map_err(|error| format!("{error:?}"))?,
    });
    Ok(())
}
fn request(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Result<oteryn_client_ui::quick_loot::QuickLootRequest, Box<dyn std::error::Error>> {
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("wrong command".into());
    };
    assert_eq!((command.capability, command.command_type), (98, 114));
    decode_quick_loot_request(&command.payload).map_err(|error| format!("{error:?}").into())
}
#[test]
fn admitted_hotkey_opens_one_source_dialog_and_loot_all_uses_real_owner_once() -> TestResult {
    let (mut app, mut commands, outbox) = fixture(true)?;
    open(&mut app)?;
    assert!(
        panel(&app)?.open,
        "CtrlAltQ must reach canonical discovery owner"
    );
    assert_eq!(
        app.world_mut()
            .query::<&Overlay>()
            .iter(app.world())
            .count(),
        1
    );
    let loot = control(&mut app, Kind::Request(Action::LootAll))?;
    app.world_mut().trigger(Activate { entity: loot });
    app.world_mut().trigger(Activate { entity: loot });
    assert_eq!(request(&mut commands)?.action, QuickLootAction::LootAll);
    assert!(commands.try_recv().is_err());
    assert_eq!(panel(&app)?.pending, Some(Action::LootAll));
    assert!(panel(&app)?.result.is_none());
    response(&outbox, CommandStatus::Accepted, true)?;
    app.update();
    assert!(panel(&app)?.pending.is_none());
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("Looted 1 of 1"))
    );
    Ok(())
}
#[test]
fn destination_remains_unconfirmed_until_accepted_and_refusal_preserves_it() -> TestResult {
    let (mut app, mut commands, outbox) = fixture(true)?;
    open(&mut app)?;
    let assignment = destination(Some(Category::Gold), false);
    let button = control(&mut app, Kind::Request(assignment.clone()))?;
    app.world_mut().trigger(Activate { entity: button });
    assert!(panel(&app)?.destinations.is_empty());
    let wire = request(&mut commands)?;
    assert_eq!(
        (
            wire.action,
            wire.category,
            wire.recipient,
            wire.recipient_id,
            wire.fallback_to_main
        ),
        (
            QuickLootAction::Assign,
            Some(Category::Gold),
            Some(Recipient::MainContainer),
            None,
            false
        )
    );
    config_response(&outbox, CommandStatus::Accepted)?;
    app.update();
    assert_eq!(panel(&app)?.destinations, vec![assignment.clone()]);
    let backpack = oteryn_session::ItemEntry {
        handle: 10.try_into()?,
        item_definition_ref: 42.try_into()?,
        appearance_id: 0,
        count: 1.try_into()?,
        sub_type: 0,
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(oteryn_session::CharacterInventory {
            main_backpack: Some(backpack),
            ..default()
        }),
        Some(Default::default()),
        true,
        true,
    );
    let open = control(&mut app, Kind::OpenDestination(Some(Category::Gold)))?;
    app.world_mut().trigger(Activate { entity: open });
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::ContainerView(oteryn_session::container_tree::ContainerViewIntent::Open {
            handle: backpack.handle,
            replace_view: None
        })
    );
    let toggle = control(
        &mut app,
        Kind::Request(destination(Some(Category::Gold), true)),
    )?;
    app.world_mut().trigger(Activate { entity: toggle });
    let _ = request(&mut commands)?;
    config_response(&outbox, CommandStatus::Rejected)?;
    app.update();
    assert_eq!(panel(&app)?.destinations, vec![assignment]);
    Ok(())
}
#[test]
fn stale_snapshot_higher_modal_and_session_end_cannot_dispatch_configuration() -> TestResult {
    let (mut app, mut commands, outbox) = fixture(true)?;
    open(&mut app)?;
    let stale = control(&mut app, Kind::Request(Action::LootAll))?;
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .quick_loot_action(Action::Select(Mode::Skip))
    );
    let _ = request(&mut commands)?;
    config_response(&outbox, CommandStatus::Accepted)?;
    // Session receipt changes the canonical snapshot before Bevy redraws.
    app.world_mut().trigger(Activate { entity: stale });
    assert!(commands.try_recv().is_err());
    app.update();
    let loot = control(&mut app, Kind::Request(Action::LootAll))?;
    let higher = app
        .world_mut()
        .spawn((GameModal, GlobalZIndex(220), Node::default()))
        .id();
    app.world_mut().trigger(Activate { entity: loot });
    assert!(commands.try_recv().is_err());
    app.world_mut().entity_mut(higher).despawn();
    app.world_mut().non_send_mut::<HostOwner>().close();
    app.world_mut().trigger(Activate { entity: loot });
    app.update();
    assert!(commands.try_recv().is_err());
    assert_eq!(
        app.world_mut()
            .query::<&Overlay>()
            .iter(app.world())
            .count(),
        0
    );
    Ok(())
}
#[test]
fn unsupported_session_does_not_queue_and_close_preserves_inflight_request() -> TestResult {
    let (mut app, mut commands, _) = fixture(false)?;
    open(&mut app)?;
    let loot = control(&mut app, Kind::Request(Action::LootAll))?;
    app.world_mut().trigger(Activate { entity: loot });
    assert!(commands.try_recv().is_err());
    let close = control(&mut app, Kind::Close)?;
    app.world_mut().trigger(Activate { entity: close });
    assert!(!panel(&app)?.open);
    let (mut app, mut commands, outbox) = fixture(true)?;
    open(&mut app)?;
    let loot = control(&mut app, Kind::Request(Action::LootAll))?;
    app.world_mut().trigger(Activate { entity: loot });
    let _ = request(&mut commands)?;
    app.update();
    let close = control(&mut app, Kind::Close)?;
    app.world_mut().trigger(Activate { entity: close });
    assert!(!panel(&app)?.open);
    assert!(panel(&app)?.pending.is_some());
    response(&outbox, CommandStatus::Accepted, true)?;
    app.update();
    assert!(!panel(&app)?.open);
    Ok(())
}

#[test]
fn fallback_keeps_the_exact_confirmed_recipient_without_exposing_its_identity() -> TestResult {
    let (mut app, mut commands, outbox) = fixture(true)?;
    open(&mut app)?;
    let assignment = Action::Destination {
        category: Some(Category::CreatureProduct),
        recipient: Recipient::Container,
        id: Some([9; 16]),
        fallback: false,
    };
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .quick_loot_action(assignment)
    );
    let _ = request(&mut commands)?;
    config_response(&outbox, CommandStatus::Accepted)?;
    app.update();
    let toggle = control(
        &mut app,
        Kind::Request(Action::Destination {
            category: Some(Category::CreatureProduct),
            recipient: Recipient::Container,
            id: Some([9; 16]),
            fallback: true,
        }),
    )?;
    app.world_mut().trigger(Activate { entity: toggle });
    let wire = request(&mut commands)?;
    assert_eq!(wire.recipient, Some(Recipient::Container));
    assert_eq!(wire.recipient_id, Some([9; 16]));
    assert!(wire.fallback_to_main);
    assert!(
        !app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("09090909"))
    );
    Ok(())
}

#[test]
fn mode_and_clear_buttons_confirm_through_existing_typed_requests() -> TestResult {
    let (mut app, mut commands, outbox) = fixture(true)?;
    open(&mut app)?;
    let select = control(&mut app, Kind::Request(Action::Select(Mode::Accept)))?;
    app.world_mut().trigger(Activate { entity: select });
    let wire = request(&mut commands)?;
    assert_eq!(
        (wire.action, wire.filter_mode),
        (QuickLootAction::FilterSelect, Some(Mode::Accept))
    );
    assert!(panel(&app)?.confirmed.is_empty());
    config_response(&outbox, CommandStatus::Accepted)?;
    app.update();
    assert_eq!(panel(&app)?.confirmed, vec![Action::Select(Mode::Accept)]);
    let clear = control(&mut app, Kind::Request(Action::Clear(Mode::Accept)))?;
    app.world_mut().trigger(Activate { entity: clear });
    let wire = request(&mut commands)?;
    assert_eq!(
        (wire.action, wire.filter_mode),
        (QuickLootAction::FilterClear, Some(Mode::Accept))
    );
    config_response(&outbox, CommandStatus::Accepted)?;
    app.update();
    assert_eq!(
        panel(&app)?.confirmed,
        vec![Action::Select(Mode::Accept), Action::Clear(Mode::Accept)]
    );
    Ok(())
}

#[test]
fn previous_session_callback_cannot_loot_in_a_replacement_play_owner() -> TestResult {
    let (mut app, _commands, previous_outbox) = fixture(true)?;
    open(&mut app)?;
    let old = control(&mut app, Kind::Request(Action::LootAll))?;
    let (link, mut replacement_commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_quick_loot_selected(true);
    link.discovery_open(98);
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    previous_outbox.bevy_quick_loot_end();
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let previous = owner.generation();
        owner.poll([960, 640]);
        assert!(owner.generation() > previous);
        owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
        owner.phase = crate::bevy_shell::owner::Phase::Playing;
    }
    // The new canonical panel is otherwise identical; only the admission generation differs.
    app.world_mut().trigger(Activate { entity: old });
    assert!(replacement_commands.try_recv().is_err());
    app.update();
    let current = control(&mut app, Kind::Request(Action::LootAll))?;
    app.world_mut().trigger(Activate { entity: current });
    assert_eq!(
        request(&mut replacement_commands)?.action,
        QuickLootAction::LootAll
    );
    Ok(())
}

#[test]
fn source_return_does_nothing_and_escape_closes_only_the_top_manage_dialog() -> TestResult {
    use bevy::input::keyboard::{Key, KeyboardInput};
    let (mut app, mut commands, _outbox) = fixture(true)?;
    open(&mut app)?;
    let key = |key_code, logical_key| KeyboardInput {
        key_code,
        logical_key,
        state: bevy::input::ButtonState::Pressed,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    };
    app.world_mut()
        .write_message(key(KeyCode::Enter, Key::Enter));
    app.update();
    assert!(panel(&app)?.open);
    let higher = app
        .world_mut()
        .spawn((GameModal, GlobalZIndex(220), Node::default()))
        .id();
    app.world_mut()
        .write_message(key(KeyCode::Escape, Key::Escape));
    app.update();
    assert!(panel(&app)?.open);
    app.world_mut().entity_mut(higher).despawn();
    // Complete the higher modal's close frame; its snapshot intentionally fences
    // the same frame so one Escape cannot also close this underlying dialog.
    app.update();
    assert!(panel(&app)?.open);
    app.world_mut()
        .write_message(key(KeyCode::Escape, Key::Escape));
    app.update();
    assert!(!panel(&app)?.open);
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn quick_loot_can_add_carried_item_and_remove_confirmed_filter_entry() -> TestResult {
    let (mut app, mut commands, outbox) = fixture(true)?;
    outbox.push(vec![oteryn_session::SessionEvent::Inventory(
        oteryn_session::AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: oteryn_session::CharacterInventory {
                main_backpack: None,
                equipment: vec![],
                entries: vec![oteryn_session::ItemEntry {
                    appearance_id: 0,
                    handle: 7.try_into()?,
                    item_definition_ref: 42.try_into()?,
                    count: 1.try_into()?,
                    sub_type: 0,
                }],
            },
        },
    )]);
    super::super::install::install_scroll_memory(&mut app);
    open(&mut app)?;
    fn named(app: &mut App, name: &str) -> Result<Entity, Box<dyn std::error::Error>> {
        app.world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(e, n)| (n.as_str() == name).then_some(e))
            .ok_or_else(|| format!("missing {name}").into())
    }
    let add = named(&mut app, "quick_loot.add.accept")?;
    app.world_mut().trigger(Activate { entity: add });
    app.update();
    app.world_mut().trigger(Activate { entity: add });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&Name>()
            .iter(app.world())
            .filter(|name| name.as_str() == "quick_loot.pick.7")
            .count(),
        1
    );
    let pick = named(&mut app, "quick_loot.pick.7")?;
    let column = app
        .world()
        .get::<ChildOf>(pick)
        .ok_or("choices column")?
        .parent();
    assert_eq!(
        app.world().get::<ChildOf>(column),
        app.world().get::<ChildOf>(add)
    );
    app.world_mut().trigger(Activate { entity: pick });
    let wire = request(&mut commands)?;
    assert_eq!(wire.action, QuickLootAction::FilterAdd);
    assert_eq!(wire.filter_definition_ref, Some(42));
    assert_eq!(wire.filter_mode, Some(Mode::Accept));
    response(&outbox, CommandStatus::Accepted, true)?;
    app.update();
    assert!(panel(&app)?.accepted.contains(&42));
    let remove = named(&mut app, "quick_loot.remove.accept.42")?;
    let filters = |app: &mut App| -> Result<Entity, Box<dyn std::error::Error>> {
        let title = app
            .world_mut()
            .query::<(Entity, &Text)>()
            .iter(app.world())
            .find_map(|(e, t)| (t.0 == "QuickLoot filter").then_some(e))
            .ok_or("filter title")?;
        Ok(app
            .world()
            .get::<ChildOf>(title)
            .ok_or("filter pane")?
            .parent())
    };
    let viewport = filters(&mut app)?;
    app.world_mut()
        .entity_mut(viewport)
        .insert(ScrollPosition(Vec2::new(0., 120.)));
    app.world_mut().trigger(Activate { entity: remove });
    assert_eq!(
        request(&mut commands)?.action,
        QuickLootAction::FilterRemove
    );
    app.update();
    let pending = filters(&mut app)?;
    assert_eq!(
        app.world().get::<ScrollPosition>(pending).map(|p| p.0.y),
        Some(120.)
    );
    config_response(&outbox, CommandStatus::Accepted)?;
    app.update();
    assert!(!panel(&app)?.accepted.contains(&42));
    let confirmed = filters(&mut app)?;
    assert_eq!(
        app.world().get::<ScrollPosition>(confirmed).map(|p| p.0.y),
        Some(120.)
    );
    Ok(())
}

#[test]
fn confirmed_filter_mutations_update_the_displayed_mode() -> TestResult {
    let (mut app, mut commands, outbox) = fixture(true)?;
    open(&mut app)?;
    let has_label = |app: &mut App, label: &str| {
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == label)
    };
    for (action, label) in [
        (Action::Select(Mode::Skip), "Confirmed: skip listed items"),
        (
            Action::Add {
                mode: Mode::Accept,
                definition: 42,
            },
            "Confirmed: only listed items",
        ),
        (
            Action::Remove {
                mode: Mode::Skip,
                definition: 42,
            },
            "Confirmed: skip listed items",
        ),
        (Action::Clear(Mode::Accept), "Confirmed: only listed items"),
    ] {
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(link.quick_loot_action(action));
        let _ = request(&mut commands)?;
        config_response(&outbox, CommandStatus::Accepted)?;
        app.update();
        assert!(has_label(&mut app, label));
    }
    Ok(())
}

#[test]
fn loot_navigation_opens_catalogue_and_store_from_panel() -> TestResult {
    for (label, catalogue) in [("Item Catalogue", true), ("Get Premium", false)] {
        let (mut app, _commands, _) = fixture(true)?;
        open(&mut app)?;
        let entity = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| (text.0 == label).then_some(parent.parent()))
            .ok_or(label)?;
        app.world_mut().trigger(Activate { entity });
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(!link.quick_loot_panel().open);
        if catalogue {
            assert!(link.discovery_panel().inspection.catalogue_open);
        } else {
            assert!(link.store_panel().open);
        }
    }
    Ok(())
}

#[test]
fn manage_containers_reads_and_edits_saved_destinations() -> TestResult {
    use oteryn_client_ui::quick_loot::{DestinationEdit, DestinationKind};
    use oteryn_session::quick_loot::{
        QuickLootDestination, QuickLootDestinations, decode_quick_loot_view_request,
        encode_quick_loot_destinations,
    };
    let (mut app, mut commands, outbox) = fixture(true)?;
    let selected = oteryn_session::GatedCommandResult {
        command_id: 0,
        server_sequence: 0,
        status: CommandStatus::Accepted,
        payload: Vec::new(),
    };
    // Select capability 607 in the same admission state used by the dialog.
    outbox.bevy_quick_loot_destinations_selected();
    open(&mut app)?;
    let read = managed_request(&mut commands)?;
    assert_eq!(read.action, QuickLootAction::ReviewDestinations);
    outbox.bevy_quick_loot_destinations_response(&oteryn_session::GatedCommandResult {
        payload: encode_quick_loot_destinations(&QuickLootDestinations {
            loot: vec![QuickLootDestination {
                category: Some(Category::Gold),
                recipient: Recipient::MainContainer,
                recipient_id: None,
            }],
            obtain: vec![],
            fallback_to_main: true,
        })
        .map_err(|error| format!("{error:?}"))?,
        ..selected.clone()
    });
    app.update();
    assert_eq!(
        panel(&app)?
            .saved_destinations
            .ok_or("saved destinations")?
            .loot[0]
            .category,
        Some(Category::Gold)
    );
    for (edit, expected) in [
        (
            DestinationEdit::Set(DestinationKind::Obtain, Some(Category::Gold), None),
            QuickLootAction::AssignObtain,
        ),
        (
            DestinationEdit::Clear(DestinationKind::Loot, Some(Category::Gold)),
            QuickLootAction::UnassignLoot,
        ),
    ] {
        let button = control(&mut app, Kind::Request(Action::Managed(edit)))?;
        app.world_mut().trigger(Activate { entity: button });
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("expected managed command".into());
        };
        assert_eq!((command.capability, command.kind), (607, 6376));
        let wire = decode_quick_loot_view_request(&command.payload, |_| None)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(wire.action, expected);
        assert_eq!(wire.category, Some(Category::Gold));
        outbox.bevy_quick_loot_destinations_response(&selected);
        app.update();
        assert_eq!(
            managed_request(&mut commands)?.action,
            QuickLootAction::ReviewDestinations
        );
        outbox.bevy_quick_loot_destinations_response(&oteryn_session::GatedCommandResult {
            payload: encode_quick_loot_destinations(&QuickLootDestinations {
                loot: vec![],
                obtain: vec![],
                fallback_to_main: true,
            })
            .map_err(|error| format!("{error:?}"))?,
            ..selected.clone()
        });
        app.update();
    }
    Ok(())
}

fn managed_request(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
) -> Result<oteryn_client_ui::quick_loot::QuickLootRequest, Box<dyn std::error::Error>> {
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected managed command".into());
    };
    assert_eq!((command.capability, command.kind), (607, 6376));
    decode_quick_loot_request(&command.payload).map_err(|error| format!("{error:?}").into())
}

#[test]
fn manage_containers_distributes_from_a_carried_source_and_reports_result() -> TestResult {
    use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
    use oteryn_session::{
        CharacterInventory, GatedCommandResult, ItemEntry,
        item_movement::{EquipmentSlot, EquippedItem},
        quick_loot::{
            QuickLootDestination, QuickLootDestinations, decode_quick_loot_view_request,
            encode_quick_loot_destinations,
        },
    };

    let (mut app, mut commands, outbox) = fixture(true)?;
    outbox.bevy_quick_loot_destinations_selected();
    let backpack = ItemEntry {
        handle: 10.try_into()?,
        item_definition_ref: 42.try_into()?,
        appearance_id: 0,
        count: 1.try_into()?,
        sub_type: 0,
    };
    let inner = 11.try_into()?;
    let equipped = ItemEntry {
        handle: 13.try_into()?,
        ..backpack
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            main_backpack: Some(backpack),
            equipment: vec![EquippedItem {
                slot: EquipmentSlot::RightHand,
                item: equipped,
            }],
            ..default()
        }),
        Some(ContainerViews {
            views: vec![
                ContainerView {
                    view_id: 0,
                    container_handle: inner,
                    parent_handle: Some(backpack.handle),
                    capacity: 8,
                    entries: vec![],
                    browse: None,
                },
                ContainerView {
                    view_id: 1,
                    container_handle: 12.try_into()?,
                    parent_handle: None,
                    capacity: 8,
                    entries: vec![],
                    browse: None,
                },
                ContainerView {
                    view_id: 2,
                    container_handle: equipped.handle,
                    parent_handle: None,
                    capacity: 8,
                    entries: vec![],
                    browse: None,
                },
            ],
        }),
        true,
        true,
    );
    open(&mut app)?;
    assert_eq!(
        managed_request(&mut commands)?.action,
        QuickLootAction::ReviewDestinations
    );
    let mut recipient_id = [9; 16];
    recipient_id[6] = 0x70;
    recipient_id[8] = 0x80;
    let saved = QuickLootDestinations {
        loot: vec![
            QuickLootDestination {
                category: None,
                recipient: Recipient::Container,
                recipient_id: Some(recipient_id),
            },
            QuickLootDestination {
                category: Some(Category::Gold),
                recipient: Recipient::MainContainer,
                recipient_id: None,
            },
        ],
        obtain: vec![],
        fallback_to_main: false,
    };
    let reply = GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: encode_quick_loot_destinations(&saved).map_err(|error| format!("{error:?}"))?,
    };
    outbox.bevy_quick_loot_destinations_response(&reply);
    app.update();

    let open_main = control(&mut app, Kind::OpenDestination(Some(Category::Gold)))?;
    app.world_mut().trigger(Activate { entity: open_main });
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::ContainerView(oteryn_session::container_tree::ContainerViewIntent::Open {
            handle: backpack.handle,
            replace_view: None
        })
    );

    let fallback = button_with_caption(&mut app, "Backpack fallback: off")?;
    app.world_mut().trigger(Activate { entity: fallback });
    let update = managed_request(&mut commands)?;
    assert_eq!(update.action, QuickLootAction::AssignLoot);
    assert_eq!(update.category, None);
    assert_eq!(update.recipient, Some(Recipient::Container));
    assert_eq!(update.recipient_id, Some(recipient_id));
    assert!(update.fallback_to_main);
    outbox.bevy_quick_loot_destinations_response(&GatedCommandResult {
        payload: vec![],
        ..reply.clone()
    });
    app.update();
    assert_eq!(
        managed_request(&mut commands)?.action,
        QuickLootAction::ReviewDestinations
    );
    let saved = QuickLootDestinations {
        fallback_to_main: true,
        ..saved
    };
    outbox.bevy_quick_loot_destinations_response(&GatedCommandResult {
        payload: encode_quick_loot_destinations(&saved).map_err(|error| format!("{error:?}"))?,
        ..reply
    });
    app.update();
    button_with_caption(&mut app, "Backpack fallback: on")?;

    let pick_source = button_with_caption(&mut app, "Distribute items")?;
    app.world_mut().trigger(Activate {
        entity: pick_source,
    });
    app.update();
    let source = button_with_caption(&mut app, "Container (11)")?;
    button_with_caption(&mut app, "Container #42 (13)")?;
    assert!(button_with_caption(&mut app, "Container (12)").is_err());
    app.world_mut().trigger(Activate { entity: source });
    app.world_mut().trigger(Activate { entity: source });
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected distribution command".into());
    };
    assert_eq!((command.capability, command.kind), (607, 6377));
    let uuid = [9; 16];
    let wire = decode_quick_loot_view_request(&command.payload, |handle| {
        (handle == inner).then_some(uuid)
    })
    .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        (wire.action, wire.corpse),
        (QuickLootAction::Distribute, Some(uuid))
    );
    assert!(commands.try_recv().is_err());

    outbox.bevy_quick_loot_managed_response(
        6377,
        &GatedCommandResult {
            payload: encode_quick_loot_result(&QuickLootResult {
                items: vec![
                    QuickLootItemResult {
                        item: [1; 16],
                        accepted: true,
                    },
                    QuickLootItemResult {
                        item: [2; 16],
                        accepted: false,
                    },
                ],
            })
            .map_err(|error| format!("{error:?}"))?,
            ..reply
        },
    );
    app.update();
    assert!(panel(&app)?.pending.is_none());
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Distributed 1 of 2 items")
    );
    Ok(())
}

fn button_with_caption(app: &mut App, caption: &str) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == caption).then_some(parent.parent()))
        .ok_or_else(|| format!("missing button: {caption}").into())
}

#[test]
fn audit_lane02_free_account_cannot_assign_a_loot_category() -> TestResult {
    use oteryn_client_runtime::{
        premium_overview::{Overview, State as PremiumState},
        raw_feature::GatedCommandResult,
    };
    let (mut app, mut commands, outbox) =
        fixture_with(true, crate::bevy_shell::gameplay_dialogs::install)?;
    outbox.premium_game_initialize(true);
    {
        let owner = app.world().non_send::<HostOwner>();
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .premium_overview_refresh();
    }
    let PlayCommand::Feature(premium) = commands.try_recv()? else {
        return Err("premium query".into());
    };
    outbox.premium_game_result(
        &premium,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: Overview {
                state: PremiumState::None,
                authority_revision: 1,
                observed_at_us: 0,
                expires_at_us: None,
                valid_for_us: 0,
                features: vec![],
            }
            .encode()
            .ok_or("free account observation")?,
        },
    );
    open(&mut app)?;
    let gold = control(
        &mut app,
        Kind::Request(destination(Some(Category::Gold), false)),
    )?;
    let default = control(&mut app, Kind::Request(destination(None, false)))?;
    assert_eq!(
        app.world().get::<Node>(gold).ok_or("gold control")?.display,
        Display::None
    );
    assert_eq!(
        app.world()
            .get::<Node>(default)
            .ok_or("default control")?
            .display,
        Display::Flex
    );
    Ok(())
}

#[test]
fn managed_category_picker_blocks_submission_after_premium_expires() -> TestResult {
    use oteryn_client_runtime::premium_overview::{Overview, State as PremiumState};
    use oteryn_client_ui::quick_loot::{DestinationEdit, DestinationKind};
    use oteryn_session::{
        CharacterInventory, GatedCommandResult, ItemEntry,
        quick_loot::{QuickLootDestinations, encode_quick_loot_destinations},
    };

    let (mut app, mut commands, outbox) = fixture(true)?;
    outbox.bevy_quick_loot_destinations_selected();
    outbox.premium_game_initialize(true);
    let backpack = ItemEntry {
        handle: 10.try_into()?,
        item_definition_ref: 42.try_into()?,
        appearance_id: 0,
        count: 1.try_into()?,
        sub_type: 0,
    };
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            main_backpack: Some(backpack),
            ..default()
        }),
        None,
        true,
        true,
    );
    let observe_premium = |app: &App,
                           commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
                           active: bool|
     -> TestResult {
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        link.premium_overview_refresh();
        let PlayCommand::Feature(query) = commands.try_recv()? else {
            return Err("premium query missing".into());
        };
        let revision = if active { 1 } else { 2 };
        outbox.premium_game_result(
            &query,
            &GatedCommandResult {
                command_id: revision,
                server_sequence: revision,
                status: CommandStatus::Accepted,
                payload: Overview {
                    state: if active {
                        PremiumState::Active
                    } else {
                        PremiumState::Expired
                    },
                    authority_revision: revision,
                    observed_at_us: if active { 0 } else { 60_000_000 },
                    expires_at_us: Some(60_000_000),
                    valid_for_us: if active { 60_000_000 } else { 0 },
                    features: vec![],
                }
                .encode()
                .ok_or("premium observation")?,
            },
        );
        assert_eq!(link.quick_loot_premium().1 == Some(true), active);
        Ok(())
    };
    observe_premium(&app, &mut commands, true)?;
    open(&mut app)?;
    assert_eq!(
        managed_request(&mut commands)?.action,
        QuickLootAction::ReviewDestinations
    );
    let saved = QuickLootDestinations {
        loot: vec![],
        obtain: vec![],
        fallback_to_main: false,
    };
    outbox.bevy_quick_loot_destinations_response(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: encode_quick_loot_destinations(&saved).map_err(|error| format!("{error:?}"))?,
    });
    app.update();

    let clear = control(
        &mut app,
        Kind::Request(Action::Managed(DestinationEdit::Clear(
            DestinationKind::Loot,
            Some(Category::Gold),
        ))),
    )?;
    let row = app
        .world()
        .get::<ChildOf>(clear)
        .ok_or("category row")?
        .parent();
    let picker = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| {
            let button = parent.parent();
            (text.0 == "Choose container"
                && app
                    .world()
                    .get::<ChildOf>(button)
                    .is_some_and(|parent| parent.parent() == row))
            .then_some(button)
        })
        .ok_or("category picker")?;
    app.world_mut().trigger(Activate { entity: picker });
    app.update();
    let choice = button_with_caption(&mut app, "Container #42 (10)")?;
    observe_premium(&app, &mut commands, false)?;
    app.world_mut().trigger(Activate { entity: choice });
    assert!(
        commands.try_recv().is_err(),
        "expired Premium must block the assignment"
    );
    app.world_mut().flush();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Premium access has expired or could not be confirmed.")
    );
    Ok(())
}
