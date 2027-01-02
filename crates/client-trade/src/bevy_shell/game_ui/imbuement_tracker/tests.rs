use super::*;
use oteryn_client_runtime::equipment::{EquipmentSlot, EquippedItem};
use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
use oteryn_client_ui::inspection::{InspectedItem, Reply, Request, decode_request, encode_reply};
use oteryn_session::{CharacterInventory, ItemEntry};
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn tracker_projects_equipped_inspection_filters_closes_and_rejects_stale_controls() -> TestResult {
    let mut owner = HostOwner::new(None)?;
    let (link, mut requests, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    link.bevy_item_details_selected(true);
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    let item = ItemEntry {
        appearance_id: 0,
        handle: 7.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    outbox.bevy_imbue_equipment(CharacterInventory {
        equipment: vec![EquippedItem {
            slot: EquipmentSlot::Head,
            item,
        }],
        ..Default::default()
    });
    link.open_imbue_tracker();
    let crate::combat_input::PlayCommand::ServerMechanic(command) = requests.try_recv()? else {
        return Err("inspection missing".into());
    };
    assert_eq!((command.capability, command.command_type), (132, 153));
    assert_eq!(
        decode_request(&command.payload).map_err(|e| format!("{e:?}"))?,
        Request::Item(item.handle)
    );
    link.bevy_item_details_response(&ServerMechanicResponse {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: encode_reply(&Reply {
            catalogue: None,
            status: 1,
            requests: vec![],
            items: vec![InspectedItem {
                slot: 0,
                definition_ref: 42,
                count: 1,
                tier: 0,
                name: "Helmet".into(),
                attributes: vec![(
                    "Imbuement Slot 1".into(),
                    "Basic Strike, lasts 00:10h while fighting.".into(),
                )],
            }],
        })
        .map_err(|e| format!("{e:?}"))?,
    });
    owner.phase = Phase::Playing;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .add_systems(Startup, crate::bevy_shell::ui::setup)
    .insert_non_send(owner);
    install(&mut app);
    app.update();
    open_menu(&mut app)?;
    assert!(texts(app.world_mut()).contains("Helmet"));
    let root = app.world().resource::<State>().root.ok_or("tracker root")?;
    assert!(app.world().get::<super::super::GameModal>(root).is_none());
    trigger(&mut app, |kind| matches!(kind, Kind::Filter("5")))?;
    app.update();
    assert!(!texts(app.world_mut()).contains("Helmet"));
    trigger(&mut app, |kind| matches!(kind, Kind::Filter("0")))?;
    app.update();
    assert!(texts(app.world_mut()).contains("10 minutes"));
    let stale = Control {
        generation: u64::MAX,
        serial: app.world().resource::<State>().serial,
        kind: Kind::Close,
    };
    perform(
        app.world().non_send::<HostOwner>(),
        app.world().resource::<State>(),
        &stale,
    );
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .imbue_panel()
            .tracker_open
    );
    trigger(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    assert!(matches!(
        requests.try_recv()?,
        crate::combat_input::PlayCommand::ServerMechanic(_)
    ));
    app.update();
    assert!(
        requests.try_recv().is_err(),
        "one equipment inspection at a time"
    );
    trigger(&mut app, |kind| matches!(kind, Kind::Close))?;
    app.update();
    assert!(app.world().resource::<State>().root.is_none());
    Ok(())
}
fn texts(world: &mut World) -> String {
    world
        .query::<&Text>()
        .iter(world)
        .map(|t| t.0.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
fn trigger(app: &mut App, matches: impl Fn(Kind) -> bool) -> TestResult {
    let world = app.world_mut();
    let entity = world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find(|(_, control)| matches(control.kind))
        .map(|(entity, _)| entity)
        .ok_or("control")?;
    world.trigger(Activate { entity });
    Ok(())
}

#[test]
fn imbuement_tracker_and_items_shortcuts_route_to_distinct_owners() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, _) = crate::play::play_channel();
    link.use_shared_frontend();
    link.bevy_item_details_selected(true);
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    let code = KeyCode::new(12)?;
    let chord = |shift| NormalizedInputEvent::Key {
        code,
        state: ButtonState::Pressed,
        modifiers: if shift {
            Modifiers::one(Modifier::Control)
                .with(Modifier::Alt)
                .with(Modifier::Shift)
        } else {
            Modifiers::one(Modifier::Control).with(Modifier::Alt)
        },
        repeat: false,
    };
    owner.route_input(&[chord(true)], false);
    let link = &owner.play.as_ref().ok_or("play")?.link;
    assert!(link.imbue_panel().tracker_open);
    assert!(!link.inspection_panel().catalogue_open);
    assert!(commands.try_recv().is_err());
    owner.route_input(
        &[NormalizedInputEvent::Key {
            code,
            state: ButtonState::Released,
            modifiers: Modifiers::one(Modifier::Control)
                .with(Modifier::Alt)
                .with(Modifier::Shift),
            repeat: false,
        }],
        false,
    );
    owner.route_input(&[chord(false)], false);
    assert!(
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .inspection_panel()
            .catalogue_open
    );
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::ServerMechanic(_)
    ));
    Ok(())
}

#[test]
fn parity_a_tracker_retains_empty_slots_and_independent_duration_groups() -> TestResult {
    let mut owner = HostOwner::new(None)?;
    let (link, mut requests, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    link.bevy_item_details_selected(true);
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    let item = ItemEntry {
        appearance_id: 0,
        handle: 7.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    outbox.bevy_imbue_equipment(CharacterInventory {
        equipment: vec![EquippedItem {
            slot: EquipmentSlot::Head,
            item,
        }],
        ..Default::default()
    });
    link.open_imbue_tracker();
    let crate::combat_input::PlayCommand::ServerMechanic(command) = requests.try_recv()? else {
        return Err("inspection missing".into());
    };
    assert_eq!((command.capability, command.command_type), (132, 153));
    assert_eq!(
        decode_request(&command.payload).map_err(|e| format!("{e:?}"))?,
        Request::Item(item.handle)
    );
    link.bevy_item_details_response(&ServerMechanicResponse {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: encode_reply(&Reply {
            catalogue: None,
            status: 1,
            requests: vec![],
            items: vec![InspectedItem {
                slot: 0,
                definition_ref: 42,
                count: 1,
                tier: 0,
                name: "Helmet".into(),
                attributes: vec![
                    (
                        "Imbuement Slot 1".into(),
                        "Basic Strike, lasts 00:10h while fighting.".into(),
                    ),
                    ("Imbuement Slot 2".into(), "empty".into()),
                    (
                        "Imbuement Slot 3".into(),
                        "Powerful Strike, lasts 04:00h while fighting.".into(),
                    ),
                ],
            }],
        })
        .map_err(|e| format!("{e:?}"))?,
    });
    owner.phase = Phase::Playing;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .add_systems(Startup, crate::bevy_shell::ui::setup)
    .insert_non_send(owner);
    install(&mut app);
    app.update();
    open_menu(&mut app)?;
    assert!(texts(app.world_mut()).contains("Helmet"));

    assert!(texts(app.world_mut()).contains("unused imbuement slot"));
    assert!(texts(app.world_mut()).contains("240 minutes"));
    let text = texts(app.world_mut());
    assert!(text.contains("10 minutes"));
    assert!(text.contains("unused imbuement slot"));
    for label in ["Under 1 hour", "No active effects"] {
        let button = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| text.0.ends_with(label).then_some(parent.parent()))
            .ok_or("duration-group control")?;
        app.world_mut().trigger(Activate { entity: button });
        app.update();
    }
    let text = texts(app.world_mut());
    assert!(text.contains("10 minutes"));
    assert!(text.contains("unused imbuement slot"));
    assert!(text.contains("240 minutes"));
    let button = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| {
            text.0
                .ends_with("3 hours or more")
                .then_some(parent.parent())
        })
        .ok_or("long-duration group")?;
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    let text = texts(app.world_mut());
    assert!(!text.contains("240 minutes"));
    assert!(!text.contains("10 minutes"));
    assert!(!text.contains("unused imbuement slot"));
    // A new server reports the exact final seconds alongside the legacy time.
    trigger(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    let _inspection = requests.try_recv()?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_item_details_response(&ServerMechanicResponse {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: encode_reply(&Reply {
                catalogue: None,
                status: 1,
                requests: vec![],
                items: vec![InspectedItem {
                    slot: 0,
                    definition_ref: 42,
                    count: 1,
                    tier: 0,
                    name: "Helmet".into(),
                    attributes: vec![
                        (
                            "Imbuement Slot 1".into(),
                            "Basic Strike, lasts 00:00h while fighting.".into(),
                        ),
                        ("Combat seconds 1".into(), "17".into()),
                        ("Imbuement Slot 2".into(), "empty".into()),
                    ],
                }],
            })
            .map_err(|error| format!("{error:?}"))?,
        });
    app.update();
    let button = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| text.0.ends_with("Under 1 hour").then_some(parent.parent()))
        .ok_or("short-duration group")?;
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    assert!(texts(app.world_mut()).contains("17 s"));
    Ok(())
}

#[path = "rebuild_cases.rs"]
mod rebuild_cases;

#[test]
fn docked_equipment_rows_match_confirmed_handles_and_filters() -> TestResult {
    use oteryn_client_ui::imbue::{
        ImbuePanel,
        equipment_tracker::{GearRecord, GearScope, Timer},
    };
    let item = ItemEntry {
        appearance_id: 108,
        handle: 7.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    let mut panel = ImbuePanel::default();
    panel.equipment.scope.push(GearScope {
        handle: item.handle,
        definition_ref: 42,
        label: "Head".into(),
    });
    panel.equipment.records.insert(
        item.handle,
        GearRecord {
            name: "Helmet".into(),
            tier: 0,
            timers: vec![Timer {
                slot: "Imbuement Slot 1".into(),
                description: "Strike".into(),
                minutes: 10,
                final_seconds: None,
            }],
            empty: vec!["Imbuement Slot 2".into()],
            ended: vec![],
        },
    );
    assert_eq!(dock::rows(&panel, &[item]).len(), 1);
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    app.update();
    let skins = app
        .world_mut()
        .remove_resource::<Skins>()
        .ok_or("the skins")?;
    for (tier, shown) in [(0, false), (3, true)] {
        if let Some(record) = panel.equipment.records.get_mut(&item.handle) {
            record.tier = tier;
        }
        let rows = dock::rows(&panel, &[item]);
        let mut world = World::new();
        let parent = world.spawn_empty().id();
        dock::populate(&mut world.commands(), &skins, parent, &rows);
        world.flush();
        assert_eq!(texts(&mut world).contains("T3"), shown, "tier {tier}");
    }
    assert!(dock::rows(&panel, &[]).is_empty());
    assert!(
        dock::rows(
            &panel,
            &[ItemEntry {
                handle: 8.try_into()?,
                ..item
            }]
        )
        .is_empty()
    );
    panel.tracker_hidden[0] = true;
    assert!(dock::rows(&panel, &[item]).is_empty());
    Ok(())
}

fn open_menu(app: &mut App) -> TestResult {
    let world = app.world_mut();
    let entity = world
        .query::<(Entity, &dock::Toggle)>()
        .iter(world)
        .find_map(|(id, toggle)| matches!(toggle, dock::Toggle::Menu).then_some(id))
        .ok_or("tracker filter menu")?;
    world.trigger(Activate { entity });
    app.update();
    assert!(app.world().resource::<State>().menu);
    Ok(())
}
