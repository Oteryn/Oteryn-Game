use super::*;
#[test]
fn container_tool_shortcuts_present_the_retained_tools() -> Result<(), Box<dyn std::error::Error>> {
    use crate::bevy_shell::owner::{ActivePlay, HostOwner, Phase};
    use oteryn_input_actions::{
        ButtonState, KeyCode as NormalizedKeyCode, Modifier, Modifiers, NormalizedInputEvent,
    };
    for (code, modifiers, title) in [
        (
            5,
            Modifiers::one(Modifier::Control).with(Modifier::Shift),
            "Browse Field",
        ),
        (
            15,
            Modifiers::one(Modifier::Control).with(Modifier::Shift),
            "Depot",
        ),
        (
            7,
            Modifiers::one(Modifier::Control).with(Modifier::Shift),
            "Depot Search",
        ),
        (
            22,
            Modifiers::one(Modifier::Control).with(Modifier::Alt),
            "Container Sort",
        ),
    ] {
        let mut owner = HostOwner::new(None)?;
        let (link, _commands, _outbox) = crate::play::play_channel();
        link.use_shared_frontend();
        let mut view =
            crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 0, &[])?;
        view.use_shared_frontend();
        owner.play = Some(ActivePlay { view, link });
        owner.phase = Phase::Playing;
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::asset::AssetPlugin::default(),
            oteryn_client_ui_bevy::GlobalUiPlugin,
        ))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<UiScale>()
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<super::super::viewport::WorldViewport>()
        .insert_non_send(owner)
        .add_systems(
            Startup,
            (crate::bevy_shell::ui::setup, super::super::setup).chain(),
        )
        .add_systems(Update, super::super::project);
        super::super::install(&mut app);
        app.update();
        app.world_mut().non_send_mut::<HostOwner>().route_input(
            &[NormalizedInputEvent::Key {
                code: NormalizedKeyCode::new(code)?,
                state: ButtonState::Pressed,
                modifiers,
                repeat: false,
            }],
            false,
        );
        app.update();
        assert!(
            app.world_mut()
                .query::<&Name>()
                .iter(app.world())
                .any(|name| name.as_str() == title),
            "{title} needs an installed presenter"
        );
    }
    Ok(())
}

#[test]
fn container_tool_depot_button_hands_off_to_the_dedicated_depot_window()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::{
        bevy_shell::owner::{ActivePlay, Phase},
        combat_input::PlayCommand,
    };
    use oteryn_client_ui::depot::{DepotAction, DepotOutcome, DepotReply};

    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_depot_initialize(true);
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(ActivePlay { view, link });
    owner.phase = Phase::Playing;
    assert!(owner.request_container_tool(ContainerTool::BrowseField, None, None));

    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<bevy::input_focus::InputFocus>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    super::super::depot::install(&mut app);
    app.update();
    let launcher = app
        .world_mut()
        .query::<(Entity, &ToolControl)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            matches!(control.action, ToolAction::Change(ContainerTool::Depot)).then_some(entity)
        })
        .ok_or("depot launcher")?;
    app.world_mut().trigger(Activate { entity: launcher });
    let PlayCommand::Depot(initial, None) = commands.try_recv()? else {
        return Err("opening Depot should browse the first box".into());
    };
    assert_eq!(initial.action, DepotAction::Browse);
    assert_eq!(initial.box_number, 1);
    outbox.bevy_depot_result(Some(DepotReply {
        outcome: DepotOutcome::Opened,
        town: Some(2),
        box_number: 1,
        page: 0,
        total: 0,
        entries: vec![],
    }));
    app.update();

    assert!(app.world().resource::<ToolUi>().root.is_none());
    let second_box = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == "Box 2").then_some(parent.parent()))
        .ok_or("dedicated depot box control")?;
    app.world_mut().trigger(Activate { entity: second_box });
    let PlayCommand::Depot(next, None) = commands.try_recv()? else {
        return Err("dedicated Depot should browse the selected box".into());
    };
    assert_eq!(next.action, DepotAction::Browse);
    assert_eq!(next.box_number, 2);
    Ok(())
}

#[test]
fn parity_a_container_sort_controls_dispatch_both_directions()
-> Result<(), Box<dyn std::error::Error>> {
    for (descending, recursive, warn, stale) in [
        (false, false, true, false),
        (true, false, true, false),
        (true, true, false, false),
        (false, true, true, false),
        (true, true, true, true),
    ] {
        exercise_sort(descending, recursive, recursive, warn, stale)?;
    }
    exercise_sort(true, true, false, true, false)?;
    exercise_sort(false, false, true, true, false)?;
    Ok(())
}

#[test]
fn nested_checked_prompts_with_recursive_preference_off() -> Result<(), Box<dyn std::error::Error>>
{
    exercise_sort(false, true, false, true, false)
}

#[test]
fn nested_unchecked_sends_without_prompt_with_recursive_preference_on()
-> Result<(), Box<dyn std::error::Error>> {
    exercise_sort(true, false, true, true, false)
}

fn exercise_sort(
    descending: bool,
    recursive: bool,
    preference: bool,
    warn: bool,
    stale: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::bevy_shell::owner::{ActivePlay, Phase};
    use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
    let mut owner = HostOwner::new(None)?;
    let (link, mut requests, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    owner.settings.preferences.gameplay.sort_recursive = preference;
    owner.settings.preferences.gameplay.warn_recursive_sort = warn;
    outbox.bevy_sort_fixture();
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        None,
        Some(ContainerViews {
            views: vec![ContainerView {
                view_id: 0,
                container_handle: 7.try_into()?,
                parent_handle: None,
                capacity: 20,
                entries: vec![],
                browse: None,
            }],
        }),
        false,
        false,
    );
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(ActivePlay { view, link });
    owner.phase = Phase::Playing;
    assert!(owner.request_container_tool(ContainerTool::Sort, None, None));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    if recursive != preference {
        let nested = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| {
                (text.0 == "Sort Nested Containers").then_some(parent.parent())
            })
            .ok_or("nested sort control")?;
        app.world_mut().trigger(Activate { entity: nested });
        app.update();
    }
    let direction = if descending {
        "descending"
    } else {
        "ascending"
    };
    let button = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| {
            (text.0 == format!("Sort container 0 by name {direction}")).then_some(parent.parent())
        })
        .ok_or("sort direction control")?;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: button });
    if recursive && warn {
        assert!(requests.try_recv().is_err());
        app.update();
        let confirm = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(label, parent)| {
                (label.0 == "Confirm recursive sort").then_some(parent.parent())
            })
            .ok_or("recursive sort confirmation")?;
        if stale {
            let owner = app.world().non_send::<HostOwner>();
            owner
                .play
                .as_ref()
                .ok_or("active play")?
                .link
                .container_sort_edit(3, "0".into());
        }
        app.world_mut()
            .trigger(bevy::ui_widgets::Activate { entity: confirm });
        if stale {
            assert!(
                requests.try_recv().is_err(),
                "consent belongs to the displayed sort"
            );
            return Ok(());
        }
    }
    let crate::combat_input::PlayCommand::Feature(command) = requests.try_recv()? else {
        return Err("sort request".into());
    };
    let request = oteryn_client_runtime::container_sort::Request::decode(&command.payload)
        .ok_or("sort decode")?;
    assert_eq!(request.descending, descending);
    assert_eq!(request.recursive, recursive);

    Ok(())
}

/// Tibia Global's container sort menu carries the "Use Manual Sort Mode" checkbox
/// (docs/reference/tibia-manual/controls.md:79). It is the same per-session mode as the
/// ToggleManualSortMode hotkey (Shift+S), shown only when the session negotiated capability 510.
#[test]
fn use_manual_sort_mode_checkbox_in_the_sort_menu_toggles_the_session_mode()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::bevy_shell::owner::{ActivePlay, Phase};
    use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
    for selected in [false, true] {
        let mut owner = HostOwner::new(None)?;
        let (link, _requests, outbox) = crate::play::play_channel();
        link.use_shared_frontend();
        outbox.bevy_sort_fixture();
        crate::play::PlayLink::bevy_manual_sort_fixture(&outbox, selected);
        crate::play::PlayLink::bevy_items_fixture(
            &outbox,
            None,
            Some(ContainerViews {
                views: vec![ContainerView {
                    view_id: 0,
                    container_handle: 7.try_into()?,
                    parent_handle: None,
                    capacity: 20,
                    entries: vec![],
                    browse: None,
                }],
            }),
            false,
            false,
        );
        let mut view =
            crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
        view.use_shared_frontend();
        owner.play = Some(ActivePlay { view, link });
        owner.phase = Phase::Playing;
        assert!(owner.request_container_tool(ContainerTool::Sort, None, None));
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Font>()
            .init_asset::<Image>()
            .insert_non_send(owner)
            .add_systems(Startup, crate::bevy_shell::ui::setup);
        install(&mut app);
        app.update();
        let checkbox = |app: &mut App| {
            app.world_mut()
                .query::<(&Text, &ChildOf)>()
                .iter(app.world())
                .find_map(|(text, parent)| {
                    (text.0 == "Use Manual Sort Mode").then_some(parent.parent())
                })
        };
        let checked = |app: &mut App, row: Entity| -> Result<bool, Box<dyn std::error::Error>> {
            let skins = app.world().resource::<Skins>();
            let (on, off) = (skins.checked.clone(), skins.unchecked.clone());
            let image = app
                .world_mut()
                .query::<(&ImageNode, &ChildOf)>()
                .iter(app.world())
                .find_map(|(image, parent)| (parent.parent() == row).then(|| image.image.clone()))
                .ok_or("checkbox indicator")?;
            assert!(image == on || image == off);
            Ok(image == on)
        };
        let active = |app: &App| {
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .is_some_and(|play| play.link.container_manual_sort_active())
        };
        let Some(row) = checkbox(&mut app) else {
            assert!(!selected, "510 shows the checkbox");
            continue;
        };
        assert!(selected, "without 510 there is no checkbox");
        assert!(!checked(&mut app, row)?);
        let live = app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?;
        live.link.container_sort_edit(3, "1".into());
        app.update();
        for expected in [true, false] {
            let row = checkbox(&mut app).ok_or("checkbox")?;
            app.world_mut()
                .trigger(bevy::ui_widgets::Activate { entity: row });
            app.update();
            assert_eq!(active(&app), expected);
            assert_eq!(
                app.world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link
                    .container_sort_panel()
                    .fields[3],
                "0"
            );
            let row = checkbox(&mut app).ok_or("checkbox after toggle")?;
            assert_eq!(checked(&mut app, row)?, expected);
        }
    }
    Ok(())
}

/// Tibia Global's depot search looks up a chosen item; the listed holdings offer that lookup
/// per item, and the server's located stacks replace the shown results.
#[test]
fn depot_search_find_item_sends_the_search_and_shows_where_it_is_stored()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::bevy_shell::owner::{ActivePlay, Phase};
    use oteryn_client_runtime::cui3::depot_search::{
        Outcome, Reply, Request, SearchResult, TierCount, decode_request, encode_reply,
    };
    use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
    let response = |depot: u32| -> Result<ServerMechanicResponse, Box<dyn std::error::Error>> {
        Ok(ServerMechanicResponse {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: encode_reply(&Reply {
                outcome: Outcome::Found,
                retrieved: 0,
                results: vec![SearchResult {
                    client_id: 321,
                    depot,
                    stash: 0,
                    inbox: 0,
                    locations: Vec::new(),
                    locations_truncated: false,
                    tiers: vec![TierCount {
                        tier: 0,
                        count: depot,
                    }],
                }],
            })
            .map_err(|error| format!("{error:?}"))?,
        })
    };
    let mut owner = HostOwner::new(None)?;
    let (link, mut requests, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_depot_search_initialize();
    outbox.bevy_depot_search_result(&response(3)?);
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(ActivePlay { view, link });
    owner.phase = Phase::Playing;
    assert!(owner.request_container_tool(ContainerTool::Search, None, None));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let find = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == "Find item 321").then_some(parent.parent()))
        .ok_or("find item control")?;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: find });
    let crate::combat_input::PlayCommand::ServerMechanic(command) = requests.try_recv()? else {
        return Err("depot search request".into());
    };
    assert_eq!(
        decode_request(&command.payload).map_err(|error| format!("{error:?}"))?,
        Request::Search { client_id: 321 }
    );
    outbox.bevy_depot_search_result(&response(7)?);
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("depot 7") && text.0.contains("Result: Item found")),
        "the located stacks are shown"
    );
    for (i, (status, message)) in [
        (
            CommandStatus::Rejected,
            "The server refused the depot search.",
        ),
        (
            CommandStatus::DuplicateOutcomeExpired,
            "The depot search result expired. Try the search again.",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let find = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| (text.0 == "Find item 321").then_some(parent.parent()))
            .ok_or("find item control")?;
        app.world_mut().trigger(Activate { entity: find });
        assert!(matches!(
            requests.try_recv()?,
            crate::combat_input::PlayCommand::ServerMechanic(command) if command.command_type == 182
        ));
        let command_id = i as u64 + 2;
        outbox.bevy_depot_search_result(&ServerMechanicResponse {
            command_id,
            server_sequence: command_id,
            status,
            payload: Vec::new(),
        });
        app.update();
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0.contains(message)),
            "{status:?}: {message}"
        );
    }
    Ok(())
}

/// A container the player arranges by hand is not sorted from the other window either.
#[test]
fn the_sort_window_sorts_nothing_in_manual_sort_mode() -> Result<(), Box<dyn std::error::Error>> {
    use crate::bevy_shell::owner::{ActivePlay, Phase};
    use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
    let mut owner = HostOwner::new(None)?;
    let (link, mut requests, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    owner.settings.preferences.gameplay.sort_recursive = true;
    owner.settings.preferences.gameplay.warn_recursive_sort = false;
    outbox.bevy_sort_fixture();
    crate::play::PlayLink::bevy_items_fixture(
        &outbox,
        None,
        Some(ContainerViews {
            views: vec![ContainerView {
                view_id: 0,
                container_handle: 7.try_into()?,
                parent_handle: None,
                capacity: 20,
                entries: vec![],
                browse: None,
            }],
        }),
        false,
        false,
    );
    crate::play::PlayLink::bevy_manual_sort_fixture(&outbox, true);
    assert!(link.toggle_container_manual_sort());
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(ActivePlay { view, link });
    owner.phase = Phase::Playing;
    assert!(owner.request_container_tool(ContainerTool::Sort, None, None));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    let play = app.world().non_send::<HostOwner>().play.as_ref();
    assert_eq!(
        play.ok_or("play")?.link.container_sort_panel().fields[3],
        "0"
    );
    let sorts: Vec<_> = app
        .world_mut()
        .query::<(Entity, &ToolControl, Has<bevy::ui::InteractionDisabled>)>()
        .iter(app.world())
        .filter_map(|(entity, control, off)| {
            matches!(control.action, ToolAction::Sort { .. }).then_some((entity, off))
        })
        .collect();
    assert_eq!(sorts.len(), 8);
    for (button, off) in sorts {
        assert!(off);
        app.world_mut().trigger(Activate { entity: button });
    }
    assert!(requests.try_recv().is_err());
    Ok(())
}
