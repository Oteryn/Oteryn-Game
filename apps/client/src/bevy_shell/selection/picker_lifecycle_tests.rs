#[test]
fn picker_arrow_navigation_and_double_click_use_current_request()
-> Result<(), Box<dyn std::error::Error>> {
    use bevy::picking::{
        backend::HitData,
        events::Pointer,
        pointer::{Location, PointerButton, PointerId},
    };
    let (bridge, callback) = SelectionBridge::new();
    let mut owner = HostOwner::new(None)?;
    owner.selection = bridge;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Startup, setup)
        .add_systems(Update, (poll, project, keyboard).chain());
    app.update();
    let worker = thread::spawn(move || {
        let rows = (0..3)
            .map(|index| crate::character_selection::CharacterRow {
                character: OwnerCharacter {
                    level: None,
                    vocation: None,
                    character_id: format!("character{index}"),
                    world_id: "world".into(),
                    name: format!("Player {index}"),
                    availability: CharacterAvailability::Available,
                },
                world_name: "World".into(),
                channels: vec![],
                available: true,
            })
            .collect::<Vec<_>>();
        callback(&rows, "character0", CancellationToken::new())
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while app
        .world()
        .non_send::<HostOwner>()
        .selection
        .pending()
        .is_none()
        && Instant::now() < deadline
    {
        app.update();
        thread::yield_now();
    }
    app.update();
    choose_route(&mut app)?;
    for (code, selected) in [
        (KeyCode::ArrowDown, 1),
        (KeyCode::ArrowUp, 0),
        (KeyCode::ArrowDown, 1),
    ] {
        app.world_mut()
            .write_message(bevy::input::keyboard::KeyboardInput {
                key_code: code,
                logical_key: bevy::input::keyboard::Key::Unidentified(
                    bevy::input::keyboard::NativeKey::Unidentified,
                ),
                state: bevy::input::ButtonState::Pressed,
                text: None,
                repeat: false,
                window: Entity::PLACEHOLDER,
            });
        app.update();
        assert_eq!(
            app.world().resource::<PickerState>().selected,
            Some(selected)
        );
    }
    app.update();
    for _ in 0..2 {
        let entity = app
            .world_mut()
            .query::<(Entity, &Target)>()
            .iter(app.world())
            .find_map(|(entity, target)| matches!(target.choice, Choice::Row(1)).then_some(entity))
            .ok_or("second row")?;
        app.world_mut().trigger(Activate { entity });
        app.world_mut().trigger(PointerClick {
            entity,
            pointer: Pointer::new(
                PointerId::Mouse,
                Location {
                    target: bevy::camera::NormalizedRenderTarget::None {
                        width: 100,
                        height: 100,
                    },
                    position: Vec2::ZERO,
                },
            ),
            button: PointerButton::Primary,
            hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
            duration: Duration::ZERO,
            count: 1,
        });
        app.update();
    }
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .selection
            .pending()
            .is_none()
    );
    while !worker.is_finished() {
        if Instant::now() >= deadline {
            return Err("selection action did not reach the picker callback".into());
        }
        std::thread::yield_now();
    }
    assert_eq!(
        worker.join().map_err(|_| "selector worker")?,
        SelectionAction::Play {
            character_id: "character1".into(),
            channel_id: None
        }
    );
    Ok(())
}

#[test]
fn character_roster_scrolls_and_shows_server_names_and_optional_emblems()
-> Result<(), Box<dyn std::error::Error>> {
    let (bridge, callback) = SelectionBridge::new();
    let mut owner = HostOwner::new(None)?;
    owner
        .settings
        .preferences
        .miscellaneous
        .character_sort_descending = true;
    owner.selection = bridge;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_systems(Startup, setup)
        .add_systems(Update, (poll, project).chain());
    crate::bevy_shell::game_ui::modal::install(&mut app);
    app.world_mut()
        .spawn((Window::default(), bevy::window::PrimaryWindow));
    app.update();
    let worker = thread::spawn(move || {
        let rows = (0..12)
            .map(|index| crate::character_selection::CharacterRow {
                character: OwnerCharacter {
                    level: None,
                    vocation: None,
                    character_id: format!("server-{index}"),
                    world_id: "world".into(),
                    name: format!("Character {index}"),
                    availability: CharacterAvailability::Available,
                },
                world_name: "Antica".into(),
                channels: Vec::new(),
                available: true,
            })
            .collect::<Vec<_>>();
        callback(&rows, "server-0", CancellationToken::new())
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while app
        .world()
        .non_send::<HostOwner>()
        .selection
        .pending()
        .is_none()
        && Instant::now() < deadline
    {
        app.world_mut().non_send_mut::<HostOwner>().selection.poll();
        thread::yield_now();
    }
    app.update();
    choose_route(&mut app)?;
    let node = |app: &mut App, name: &str| {
        app.world_mut()
            .query::<(Entity, &Name, &Node)>()
            .iter(app.world())
            .find_map(|(entity, candidate, node)| {
                (candidate.as_str() == name).then(|| (entity, node.clone()))
            })
            .ok_or(format!("{name} absent"))
    };
    assert_eq!(node(&mut app, "selection.window")?.1.width, px(772.));
    let (list, list_node) = node(&mut app, "selection.list")?;
    assert!(list_node.flex_grow > 0.);
    assert_eq!(list_node.overflow, Overflow::scroll_y());
    node(&mut app, "selection.character.card")?;
    // The full roster is in one scroll area, with the selected player's real identity.
    let rows = app
        .world()
        .get::<Children>(list)
        .ok_or("rows")?
        .iter()
        .collect::<Vec<_>>();
    assert_eq!(rows.len(), 12);
    assert!(matches!(
        app.world()
            .get::<Target>(rows[0])
            .ok_or("first sorted row")?
            .choice,
        Choice::Row(9)
    ));
    #[derive(Resource, Default)]
    struct Revealed(Option<Entity>);
    app.init_resource::<Revealed>().add_observer(
        |event: On<bevy::ui_widgets::ScrollIntoView>, mut seen: ResMut<Revealed>| {
            seen.0 = Some(event.entity);
        },
    );
    use bevy::ecs::system::RunSystemOnce;
    app.world_mut()
        .run_system_once(reveal_selection)
        .map_err(|e| format!("{e:?}"))?;
    let shown = app
        .world()
        .resource::<Revealed>()
        .0
        .ok_or("selection reveal")?;
    assert!(matches!(
        app.world()
            .get::<Target>(shown)
            .ok_or("revealed row")?
            .choice,
        Choice::Row(0)
    ));
    assert!(rows.iter().all(|row| {
        app.world()
            .get::<Node>(*row)
            .is_some_and(|node| node.height == px(48.))
    }));
    let labels: Vec<String> = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect();
    for label in [
        "Nowa postać",
        "Konto",
        "Odśwież",
        "Trening offline",
        "Wejdź do gry",
        "Anuluj",
        "Pokaż emblematy",
        "Character 0",
        "Antica",
        "Automatyczny",
    ] {
        assert!(labels.iter().any(|text| text == label), "{label}");
    }
    assert!(
        labels
            .iter()
            .all(|text| text != "Level" && text != "Vocation")
    );
    let toggle = app
        .world_mut()
        .query::<(Entity, &PickerControl)>()
        .iter(app.world())
        .find_map(|(entity, control)| (control.id == "selection.show_outfits").then_some(entity))
        .ok_or("show outfits")?;
    app.world_mut()
        .trigger(bevy::ui_widgets::ValueChange::<bool> {
            source: toggle,
            value: true,
            is_final: true,
        });
    app.update();
    let emblems = app
        .world_mut()
        .query::<&Name>()
        .iter(app.world())
        .filter(|name| name.as_str() == "selection.crest")
        .count();
    assert_eq!(
        emblems, 13,
        "one emblem per visible roster row plus the card"
    );
    let (list, _) = node(&mut app, "selection.list")?;
    let first = app
        .world()
        .get::<Children>(list)
        .and_then(|children| children.iter().next())
        .ok_or("row")?;
    assert_eq!(app.world().get::<Node>(first).ok_or("row")?.height, px(66.));
    let id = app
        .world()
        .non_send::<HostOwner>()
        .selection
        .pending()
        .ok_or("pending")?
        .id;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .selection
        .respond(id, SelectionAction::Cancel);
    while !worker.is_finished() {
        if Instant::now() >= deadline {
            return Err("selection action did not reach the picker callback".into());
        }
        std::thread::yield_now();
    }
    assert_eq!(
        worker.join().map_err(|_| "selector worker")?,
        SelectionAction::Cancel
    );
    Ok(())
}

#[test]
fn picker_uses_the_bundled_font_in_installed_client() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .insert_resource(crate::bevy_shell::BuiltInFont)
        .add_systems(Startup, setup);
    app.update();
    assert_eq!(app.world().resource::<Skin>().font, Handle::default());
    Ok(())
}

#[test]
fn a_frame_without_a_request_keeps_the_outfit_choice() -> Result<(), Box<dyn std::error::Error>> {
    let (bridge, _callback) = SelectionBridge::new();
    let mut owner = HostOwner::new(None)?;
    owner.selection = bridge;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Startup, setup)
        .add_systems(Update, (poll, project, keyboard).chain());
    app.update();
    // The picker's Refresh cancels the request before the next one arrives.
    app.world_mut().resource_mut::<PickerState>().outfits = true;
    app.update();
    assert!(app.world().resource::<PickerState>().outfits);
    Ok(())
}
