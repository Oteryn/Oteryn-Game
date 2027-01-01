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
    let sheet = read(Section::Look.compiled())?;
    assert!(!sheet.is_empty());
    assert_eq!(*DEFAULTS, sheet);
    assert_eq!(over_defaults(Sheet::new()), sheet);
    Ok(())
}

#[test]
fn an_edit_keeps_the_compiled_fields_that_it_leaves_out() -> TestResult {
    let sheet = over_defaults(parse(r#"{"quick_loot.right":{"width":300}}"#).ok_or("sheet")?);
    let style = sheet.get("quick_loot.right").ok_or("rule")?;
    assert_eq!(
        (style.width, style.row_gap),
        (Some(Length(px(300.))), Some(Length(px(5.))))
    );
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
    let (name, node, mark) = styled("quick_loot.right", Node::default());
    assert_eq!((node.width, node.row_gap), (px(265.), px(5.)));
    install_defaults(&mut app);
    // What the game sets before the first visit of the sheet stays.
    let moved = Node {
        width: px(70.),
        ..node
    };
    let id = app.world_mut().spawn((name, moved.clone(), mark)).id();
    app.update();
    assert_eq!(app.world().get::<Node>(id), Some(&moved));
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

#[test]
fn nodes_with_their_own_names_follow_their_shared_rule() -> TestResult {
    let mut app = App::new();
    install_defaults(&mut app);
    let id = app
        .world_mut()
        .spawn((
            Name::new("third of many"),
            styled_as("quick_loot.right", Node::default()),
        ))
        .id();
    app.update();
    let width = |app: &App| app.world().get::<Node>(id).map(|node| node.width);
    assert_eq!(width(&app), Some(px(265.)));
    live(&mut app, r#"{"quick_loot.right":{"width":50}}"#)?;
    assert_eq!(width(&app), Some(px(50.)));
    Ok(())
}

/// Every source file of the window crates, without their tests.
fn window_code() -> std::io::Result<Vec<String>> {
    let mut code = Vec::new();
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut folders: Vec<_> = std::fs::read_dir(crates)?
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("client-"))
        .map(|entry| entry.path().join("src"))
        .filter(|path| path.is_dir())
        .collect();
    while let Some(folder) = folders.pop() {
        for path in std::fs::read_dir(folder)?
            .flatten()
            .map(|entry| entry.path())
        {
            if path.to_string_lossy().contains("tests") {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|kind| kind == "rs") {
                code.push(std::fs::read_to_string(path)?);
            }
        }
    }
    Ok(code)
}

/// The names that the window code passes as a literal to a function of this module.
fn names_passed_to(function: &str) -> std::io::Result<std::collections::BTreeSet<String>> {
    let call = format!("sheet::{function}(");
    let mut names = std::collections::BTreeSet::new();
    for code in window_code()? {
        names.extend(code.split(&call).skip(1).filter_map(|rest| {
            let name = rest.trim_start().strip_prefix('"')?;
            Some(name.split_once('"')?.0.to_owned())
        }));
    }
    Ok(names)
}

/// The look of the windows belongs into `ui.json`. What is still written in the code may only
/// become less: when a line moves into the file, lower its number here.
#[test]
fn no_new_look_is_written_in_the_code() -> std::io::Result<()> {
    let code = window_code()?;
    for (what, most) in [
        ("BackgroundColor(Color::srgb", 22),
        ("BorderColor::all(Color::srgb", 10),
        ("TextColor(Color::srgb", 28),
        ("width: px(", 213),
        ("height: px(", 231),
        ("padding: UiRect::", 25),
        ("margin: UiRect::", 34),
    ] {
        let found: usize = code.iter().map(|code| code.matches(what).count()).sum();
        assert!(found <= most, "{what} {found} times: put it into ui.json");
    }
    Ok(())
}

#[test]
fn code_and_sheet_name_the_same_colours() -> std::io::Result<()> {
    let mut styled = names_passed_to("styled")?;
    styled.extend(names_passed_to("styled_as")?);
    type Has = fn(&Style) -> bool;
    let kinds: [(&str, Has); 3] = [
        ("background", |style| style.background.is_some()),
        ("border_color", |style| style.border_color.is_some()),
        ("text_color", |style| style.text_rgb.is_some()),
    ];
    for (function, has) in kinds {
        let read = names_passed_to(function)?;
        for name in &read {
            assert!(DEFAULTS.get(name).is_some_and(has), "{function}: {name}");
        }
        for (name, _) in DEFAULTS
            .iter()
            .filter(|(name, style)| has(style) && styled.contains(*name))
        {
            assert!(read.contains(name), "{name} never reads its {function}");
        }
    }
    Ok(())
}
