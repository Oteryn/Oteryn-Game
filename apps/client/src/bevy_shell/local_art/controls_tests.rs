use super::super::tests::{TestResult, write};
use super::*;

fn app(root: &std::path::Path) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .insert_resource(LocalArt::at(root));
    install(&mut app);
    app
}
/// A button of this size with a caption.
fn button(app: &mut App, side: f32, caption: &str) -> [Entity; 2] {
    let world = app.world_mut();
    let button = world
        .spawn((
            Node {
                width: px(side),
                height: px(side),
                ..default()
            },
            ImageNode::default(),
            source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
        ))
        .id();
    let caption = world
        .spawn((
            Text::new(caption),
            source::ButtonCaption,
            Node::default(),
            ChildOf(button),
        ))
        .id();
    [button, caption]
}
fn hidden(app: &App, caption: Entity) -> bool {
    app.world()
        .get::<Node>(caption)
        .is_some_and(|node| node.display == Display::None)
}

#[test]
fn small_buttons_take_the_picture_of_their_sign() -> TestResult {
    let folder = tempfile::tempdir()?;
    for ButtonArt(pair) in [CLOSE, LEFT, STEPS[1]] {
        for art in pair {
            write(folder.path(), art)?;
        }
    }
    let mut app = app(folder.path());
    let [close, sign] = button(&mut app, 12., "x");
    let [left, arrow] = button(&mut app, 20., "<");
    let [step, plus] = button(&mut app, 20., "+");
    app.world_mut().entity_mut(step).insert(STEPS[1]);
    let [absent, right] = button(&mut app, 20., ">");
    let [named, caption] = button(&mut app, 20., "OK");
    app.update();
    let world = app.world();
    let local = world.resource::<LocalArt>();
    let up = |entity| {
        world
            .get::<source::ButtonImages>(entity)
            .map(|images| images.up.clone())
    };
    for (entity, ButtonArt([picture, _])) in [(close, CLOSE), (left, LEFT), (step, STEPS[1])] {
        assert_eq!(up(entity).as_ref(), local.known(picture));
        assert_eq!(
            world.get::<Node>(entity).map(|node| node.width),
            Some(px(picture.width as f32))
        );
    }
    for text in [sign, arrow, plus] {
        assert!(hidden(&app, text));
    }
    // A button without its picture or without a known sign stays as it was.
    for (entity, text) in [(absent, right), (named, caption)] {
        assert_eq!(up(entity), Some(Handle::default()));
        assert!(!hidden(&app, text));
    }
    Ok(())
}

/// Marks as a window makes them: a radio button, one that is not chosen, a fixed check box.
fn marks(app: &mut App) -> Result<[Entity; 3], &'static str> {
    let mut images = app
        .world_mut()
        .get_resource_mut::<Assets<Image>>()
        .ok_or("no images")?;
    let blank = images.add(Image::default());
    let world = app.world_mut();
    let checked = world
        .resource_scope(|world, mut local: Mut<LocalArt>| {
            let mut images = world.get_resource_mut::<Assets<Image>>()?;
            local.get(&mut images, CHECKED)
        })
        .unwrap_or_else(|| blank.clone());
    let unchecked = Handle::<Image>::default();
    world.insert_resource(Skins {
        buttons: source::ButtonImages {
            up: blank.clone(),
            down: blank.clone(),
        },
        checked: checked.clone(),
        unchecked: unchecked.clone(),
        frame: blank.clone(),
        inset: blank,
        font: Handle::default(),
    });
    let on = world.spawn((Node::default(), Checked)).id();
    let off = world.spawn(Node::default()).id();
    let fixed = world
        .spawn((Node::default(), Checked, InteractionDisabled))
        .id();
    Ok([
        world
            .spawn((RadioMark, ImageNode::new(checked.clone()), ChildOf(on)))
            .id(),
        world
            .spawn((RadioMark, ImageNode::new(unchecked), ChildOf(off)))
            .id(),
        world.spawn((ImageNode::new(checked), ChildOf(fixed))).id(),
    ])
}
fn image(app: &App, entity: Entity) -> Option<Handle<Image>> {
    app.world()
        .get::<ImageNode>(entity)
        .map(|image| image.image.clone())
}

#[test]
fn radio_buttons_and_fixed_check_boxes_show_their_own_pictures() -> TestResult {
    let folder = tempfile::tempdir()?;
    for art in [CHECKED, CHECKED_OFF, RADIO_ON, RADIO] {
        write(folder.path(), art)?;
    }
    let mut app = app(folder.path());
    let [on, off, fixed] = marks(&mut app)?;
    app.update();
    let known = |app: &App, art| app.world().resource::<LocalArt>().known(art).cloned();
    assert_eq!(image(&app, on), known(&app, RADIO_ON));
    assert_eq!(image(&app, off), known(&app, RADIO));
    assert_eq!(image(&app, fixed), known(&app, CHECKED_OFF));
    let row = app.world().get::<ChildOf>(fixed).ok_or("no row")?.parent();
    app.world_mut()
        .entity_mut(row)
        .remove::<InteractionDisabled>();
    app.update();
    assert_eq!(image(&app, fixed), known(&app, CHECKED));
    Ok(())
}

#[test]
fn without_pictures_radio_buttons_keep_the_check_mark() -> TestResult {
    let folder = tempfile::tempdir()?;
    let mut app = app(folder.path());
    let marks = marks(&mut app)?;
    let before = marks.map(|mark| image(&app, mark));
    app.update();
    assert_eq!(marks.map(|mark| image(&app, mark)), before);
    Ok(())
}

#[test]
fn a_sign_replaces_the_caption_and_follows_the_state_of_its_button() -> TestResult {
    const ON: Art = Art::new("images/on.png", 40, 9);
    const OFF: Art = Art::new("images/off.png", 40, 9);
    let sign = Sign {
        cell: Some([20, 0, 20, 9]),
        disabled: Some(OFF),
        width: Some(35.),
        ..Sign::new(ON.file, 40, 9)
    };
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            write(folder.path(), ON)?;
            write(folder.path(), OFF)?;
        }
        let mut app = app(folder.path());
        let [entity, caption] = button(&mut app, 60., "word");
        app.world_mut().entity_mut(entity).insert(sign);
        app.update();
        let cell = vec![Rect::new(20., 0., 40., 9.)];
        let drawn = |app: &App, art| super::super::tests::cells(app, entity, art);
        assert_eq!(hidden(&app, caption), present);
        let width = app.world().get::<Node>(entity).map(|node| node.width);
        assert_eq!(width, Some(px(if present { 35. } else { 60. })));
        assert_eq!(drawn(&app, ON) == cell, present);
        app.world_mut()
            .entity_mut(entity)
            .insert(InteractionDisabled);
        app.update();
        assert_eq!(drawn(&app, OFF) == cell, present);
        assert!(drawn(&app, ON).is_empty());
    }
    Ok(())
}

/// The nodes below `root` that hold a drawing of our own and whether each is hidden.
fn drawings(app: &App, root: Entity) -> Vec<bool> {
    let world = app.world();
    let mut found = Vec::new();
    let mut open = vec![root];
    while let Some(entity) = open.pop() {
        if world.get::<BuiltIn>(entity).is_some() {
            found.push(hidden(app, entity));
        }
        if let Some(children) = world.get::<Children>(entity) {
            open.extend(children.iter());
        }
    }
    found
}

#[test]
fn the_drawn_arrow_and_cross_give_way_to_the_pictures() -> TestResult {
    use oteryn_client_kit::bevy_shell::game_ui::parts;
    let point = parts::POINTERS[1].picture;
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            let ButtonArt([up, down]) = CLEAR;
            for art in [point, up, down] {
                write(folder.path(), art)?;
            }
        }
        let (mut app, skins) = super::super::tests::window_app(folder.path());
        let parent = app.world_mut().spawn(Node::default()).id();
        let field = app.world_mut().spawn(Node::default()).id();
        let mut commands = app.world_mut().commands();
        parts::arrow(&mut commands, parent, true);
        let clear = parts::clear_button(&mut commands, &skins, field, field);
        app.world_mut().flush();
        app.update();
        app.update();
        assert_eq!(drawings(&app, parent), [present]);
        assert_eq!(drawings(&app, clear), [present]);
        let drawn = super::super::tests::cells(&app, parent, point).len();
        assert_eq!(drawn, usize::from(present));
    }
    Ok(())
}

#[test]
fn a_mark_of_the_map_is_its_own_cell_of_the_picture() -> TestResult {
    for present in [true, false] {
        let folder = tempfile::tempdir()?;
        if present {
            write(folder.path(), MAP_MARKS)?;
        }
        let mut app = app(folder.path());
        let parent = app.world_mut().spawn((Node::default(), map_mark(3))).id();
        let drawing = app
            .world_mut()
            .spawn((Node::default(), BuiltIn, ChildOf(parent)))
            .id();
        app.update();
        assert_eq!(hidden(&app, drawing), present);
        let cells = super::super::tests::cells(&app, parent, MAP_MARKS);
        let star = Rect::new(33., 0., 44., 11.);
        assert_eq!(cells, if present { vec![star] } else { vec![] });
    }
    Ok(())
}
