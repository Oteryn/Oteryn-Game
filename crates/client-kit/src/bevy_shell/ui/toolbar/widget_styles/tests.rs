//! The sheet on its own and on live nodes.
use super::*;
type TestResult = Result<(), &'static str>;

#[test]
fn bundled_styles_apply_without_editor_or_disk_access() -> TestResult {
    let mut app = App::new();
    install_defaults(&mut app);
    let id = app
        .world_mut()
        .spawn((Name::new("quick_loot.right"), Node::default()))
        .id();
    app.update();
    let node = app.world().get::<Node>(id).ok_or("node")?;
    assert_eq!(node.width, px(265.));
    assert_eq!(node.row_gap, px(5.));
    assert_eq!(
        app.world().resource::<Current>().height("Skills"),
        Some(348.)
    );
    Ok(())
}

#[test]
fn frame_style_can_replace_and_restore_a_textured_centre() -> TestResult {
    let mut app = App::new();
    app.init_resource::<Current>().add_systems(Update, apply);
    let id = app
        .world_mut()
        .spawn((
            Name::new("prey.details"),
            Node::default(),
            Frame { insets: [1.; 4] },
        ))
        .id();
    app.world_mut().resource_mut::<Current>().0 =
        parse(r#"{"prey.details":{"background":[73,73,73,255]}}"#).ok_or("style")?;
    app.update();
    assert_eq!(
        app.world().get::<FrameFill>(id),
        Some(&FrameFill(Color::srgba_u8(73, 73, 73, 255)))
    );
    app.world_mut().resource_mut::<Current>().0.clear();
    app.update();
    assert!(app.world().get::<FrameFill>(id).is_none());
    Ok(())
}
#[test]
fn live_widget_rules_update_existing_and_new_nodes_and_restore_defaults() -> TestResult {
    let mut app = App::new();
    app.init_resource::<Current>().add_systems(Update, apply);
    let spawn = |app: &mut App| {
        app.world_mut()
            .spawn((
                Name::new("exit.panel"),
                Node {
                    width: px(392.),
                    ..default()
                },
            ))
            .id()
    };
    let a = spawn(&mut app);
    app.update();
    let raw = r#"{"exit.panel":{"width":470,"padding":[12,4,4,4]}}"#;
    app.world_mut().resource_mut::<Current>().0 = parse(raw).ok_or("style")?;
    app.update();
    let b = spawn(&mut app);
    app.update();
    for e in [a, b] {
        assert_eq!(app.world().get::<Node>(e).ok_or("node")?.width, px(470.));
    }
    app.world_mut().resource_mut::<Current>().0.clear();
    app.update();
    for e in [a, b] {
        assert_eq!(app.world().get::<Node>(e).ok_or("node")?.width, px(392.));
    }
    assert!(parse(r#"{"exit.panel":{"width":0}}"#).is_none());
    assert!(parse(r#"{"exit.panel":{"script":"bad"}}"#).is_none());
    Ok(())
}

/// A sheet over the compiled one, on a running app.
fn live(app: &mut App, raw: &str) -> TestResult {
    app.world_mut().resource_mut::<Current>().0 = over_defaults(parse(raw).ok_or("sheet")?);
    app.update();
    Ok(())
}

#[test]
fn the_checked_in_sheet_is_valid_and_survives_an_empty_edit() -> Result<(), String> {
    let sheet = read(FILE)?;
    assert!(!sheet.is_empty());
    assert_eq!(*DEFAULTS, sheet);
    assert_eq!(over_defaults(Sheet::new()), sheet);
    Ok(())
}

#[test]
fn an_edit_keeps_the_compiled_fields_that_it_leaves_out() -> TestResult {
    let sheet = over_defaults(parse(r#"{"quick_loot.right":{"width":300}}"#).ok_or("sheet")?);
    let style = sheet.get("quick_loot.right").ok_or("rule")?;
    assert_eq!((style.width, style.row_gap), (Some(300), Some(5)));
    Ok(())
}

#[test]
fn values_out_of_range_name_their_rule() {
    for raw in [
        r#"{"a":{"height":0}}"#,
        r#"{"a":{"right":4097}}"#,
        r#"{"a":{"margin":[0,0,2000,0]}}"#,
        r#"{"a":{"border":[0,0,0,300]}}"#,
        r#"{"a":{"font_size":2}}"#,
    ] {
        assert!(
            read(raw).is_err_and(|error| error.starts_with("a:")),
            "{raw}"
        );
    }
}

#[test]
fn a_spawned_node_already_has_the_look_of_its_rule() -> TestResult {
    let mut app = App::new();
    let (name, node) = styled("quick_loot.right", Node::default());
    assert_eq!((node.width, node.row_gap), (px(265.), px(5.)));
    install_defaults(&mut app);
    let id = app.world_mut().spawn((name, node.clone())).id();
    app.update();
    assert_eq!(app.world().get::<Node>(id), Some(&node));
    assert_eq!(styled("no such rule", Node::default()).1, Node::default());
    Ok(())
}

#[test]
fn a_changed_sheet_restyles_open_nodes_but_not_what_the_game_set() -> TestResult {
    let mut app = App::new();
    install_defaults(&mut app);
    let id = app
        .world_mut()
        .spawn((
            styled("quick_loot.right", Node::default()),
            BorderColor::DEFAULT,
        ))
        .id();
    app.update();
    // The running game moves the node; an edit of another field leaves that alone.
    app.world_mut().get_mut::<Node>(id).ok_or("node")?.width = px(40.);
    live(
        &mut app,
        r#"{"quick_loot.right":{"margin":[1,2,-3,4],"border":[1,1,1,1],
            "min_width":20,"border_color":[9,8,7,255]}}"#,
    )?;
    let node = app.world().get::<Node>(id).ok_or("node")?;
    assert_eq!(node.width, px(40.));
    assert_eq!(node.min_width, px(20.));
    assert_eq!(node.border, UiRect::all(px(1.)));
    assert_eq!(
        node.margin,
        UiRect {
            top: px(1.),
            right: px(2.),
            bottom: px(-3.),
            left: px(4.)
        }
    );
    assert_eq!(
        app.world().get::<BorderColor>(id),
        Some(&BorderColor::all(Color::srgba_u8(9, 8, 7, 255)))
    );
    live(&mut app, r#"{"quick_loot.right":{"width":50}}"#)?;
    let node = app.world().get::<Node>(id).ok_or("node")?;
    assert_eq!((node.width, node.margin), (px(50.), UiRect::default()));
    Ok(())
}

#[test]
fn a_rule_sets_the_full_size_of_zoomed_nodes_and_text() -> TestResult {
    let mut app = App::new();
    install_defaults(&mut app);
    let node = app
        .world_mut()
        .spawn((
            Name::new("zoomed"),
            Node {
                width: px(60.),
                ..default()
            },
            window_layout::Scaled {
                width: Some(30.),
                ..default()
            },
        ))
        .id();
    let text = app
        .world_mut()
        .spawn((
            Name::new("caption"),
            Node::default(),
            TextFont::from_font_size(11.),
        ))
        .id();
    app.update();
    live(
        &mut app,
        r#"{"zoomed":{"width":40},"caption":{"font_size":14}}"#,
    )?;
    assert_eq!(app.world().get::<Node>(node).ok_or("node")?.width, px(60.));
    let scaled = app.world().get::<window_layout::Scaled>(node);
    assert_eq!(scaled.ok_or("scaled")?.width, Some(40.));
    let font = |app: &App| app.world().get::<TextFont>(text).map(|font| font.font_size);
    assert_eq!(font(&app), Some(FontSize::Px(14.)));
    live(&mut app, "{}")?;
    assert_eq!(font(&app), Some(FontSize::Px(11.)));
    Ok(())
}
