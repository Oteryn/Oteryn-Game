use super::*;

#[test]
fn menu_handle_restores_grid_and_touch_zoom_changes_hud_scale()
-> Result<(), Box<dyn std::error::Error>> {
    use bevy::input::touch::{TouchInput, TouchPhase};
    let mut owner = HostOwner::new(None)?;
    let (link, _, _) = crate::play::play_channel();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        bevy::input::InputPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<SidebarWidgets>()
    .insert_non_send(owner)
    .add_systems(
        Startup,
        (
            crate::bevy_shell::ui::setup,
            |mut commands: Commands, skins: Res<Skins>| {
                let parent = commands.spawn(Node::default()).id();
                spawn(&mut commands, &skins, parent);
            },
        )
            .chain(),
    )
    .add_systems(Update, project);
    app.update();
    let named = |app: &mut App, name: &str| -> Result<Entity, String> {
        app.world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(entity, n)| (n.as_str() == name).then_some(entity))
            .ok_or_else(|| format!("missing {name}"))
    };
    let grid = named(&mut app, "Control buttons")?;
    let toggle = named(&mut app, "Toggle top menu")?;
    // Store and the toggle share the top row, which the toggle does not hide; Options and
    // Logout sit side by side in the row below.
    let mut buttons = app.world_mut().query::<(Entity, &ControlButton)>();
    let mut found = |wanted: fn(&ControlButton) -> bool| {
        buttons
            .iter(app.world())
            .find_map(|(entity, button)| wanted(button).then_some(entity))
            .ok_or("control button")
    };
    let store = found(|button| matches!(button, ControlButton::Store))?;
    let options = found(|button| matches!(button, ControlButton::Options))?;
    let logout = found(|button| matches!(button, ControlButton::Logout))?;
    let parent = |entity: Entity| {
        app.world()
            .get::<ChildOf>(entity)
            .map(ChildOf::parent)
            .ok_or("parent")
    };
    let header = parent(store)?;
    assert_eq!(parent(toggle)?, header);
    assert_ne!(header, grid);
    for (entity, width, height) in [
        (store, 108., 20.),
        (toggle, 44., 20.),
        (options, 20., 20.),
        (logout, 20., 20.),
    ] {
        let node = app.world().get::<Node>(entity).ok_or("button node")?;
        assert_eq!((node.width, node.height), (px(width), px(height)));
    }
    let body = app.world().get::<Node>(grid).ok_or("control panel")?;
    assert_eq!(body.padding.left, px(6.));
    assert_eq!(body.margin.top, px(6.));
    let row = app
        .world()
        .get::<Children>(header)
        .ok_or("header")?
        .iter()
        .collect::<Vec<_>>();
    assert_eq!(row, [store, toggle]);
    let pair = parent(options)?;
    assert_eq!(parent(logout)?, pair);
    let side = app.world().get::<Node>(pair).ok_or("pair")?;
    assert_eq!(side.flex_direction, FlexDirection::Row);
    let toolbar = app
        .world_mut()
        .query_filtered::<&Node, With<ControlGrid>>()
        .single(app.world())?;
    let expected: Vec<RepeatedGridTrack> = RepeatedGridTrack::px(5u16, 20.);
    assert_eq!(toolbar.grid_template_columns, expected);
    assert_eq!((toolbar.column_gap, toolbar.row_gap), (px(2.), px(2.)));
    for display in [Display::None, Display::Flex] {
        app.world_mut().trigger(Activate { entity: toggle });
        app.update();
        assert_eq!(
            app.world().get::<Node>(grid).ok_or("grid")?.display,
            display
        );
    }
    let window = app.world_mut().spawn_empty().id();
    app.world_mut().write_message(TouchInput {
        phase: TouchPhase::Started,
        position: Vec2::ZERO,
        window,
        force: None,
        id: 1,
    });
    app.update();
    let original = app
        .world()
        .non_send::<HostOwner>()
        .settings
        .preferences
        .interface_scale;
    for (name, scale) in [("Zoom in", original + 50), ("Zoom out", original)] {
        let entity = named(&mut app, name)?;
        assert_ne!(
            app.world().get::<Node>(entity).ok_or("zoom")?.display,
            Display::None
        );
        app.world_mut().trigger(Activate { entity });
        assert_eq!(
            app.world()
                .non_send::<HostOwner>()
                .settings
                .preferences
                .interface_scale,
            scale
        );
    }
    Ok(())
}
