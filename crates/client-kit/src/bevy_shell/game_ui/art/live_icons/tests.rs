//! Which icon has a picture, and an edit on slots that are shown.
use super::super::{SLOTS, condition_art, install, own_icons::*, spawn};
use super::*;
use crate::bevy_shell::{
    local_art::icons::{
        self,
        tests::{BLUE, RED, TestResult, write},
    },
    ui::toolbar::grid,
};

#[test]
fn every_icon_has_a_picture_or_a_line_of_its_own() {
    let pairs = [BUTTONS, SMALL_BUTTONS, PURSE, SIDEBAR, BOOST].concat();
    let mut drawn: HashSet<&str> = pairs.iter().map(|(key, _)| *key).collect();
    drawn.extend(
        WHOLE
            .iter()
            .chain(own_symbols::SYMBOLS)
            .map(|(key, _)| *key),
    );
    drawn.extend(SHEETS.iter().map(|(key, ..)| *key));
    drawn.extend(CENTRED.iter().map(|(key, ..)| *key));
    drawn.extend(ARROWS.iter().map(|(key, ..)| *key));
    let mut keys: Vec<String> = SLOTS.iter().map(|(key, _)| (*key).to_owned()).collect();
    keys.extend(grid::entries().map(|(label, ..)| grid::key(label)));
    keys.extend([condition_art::RESTING, "chat-split", "control-store"].map(str::to_owned));
    for key in keys {
        let line = icons::compiled().contains_key(&format!("{}{key}", icons::SLOT));
        assert!(
            line != drawn.contains(key.as_str()),
            "{key} needs a picture or a line, and not both"
        );
    }
}

#[test]
fn an_edit_gives_and_takes_the_picture_of_a_shown_slot() -> TestResult {
    let folder = tempfile::tempdir()?;
    let locked = "images/icon-locked.png";
    write(folder.path(), locked, &[RED; 8], 12)?;
    write(folder.path(), "mine/blue.png", &[BLUE], 1)?;
    let mut app = App::new();
    app.insert_resource(Assets::<Image>::default())
        .insert_resource(LocalArt::at(folder.path()));
    install(&mut app);
    app.add_systems(Update, receive.run_if(resource_exists::<Inbox<Map>>));
    let mut commands = app.world_mut().commands();
    let [lock, store] = ["bar-locked", "control-store"]
        .map(|key| spawn(&mut commands, &default(), key, "T", Vec2::splat(12.)));
    app.world_mut().flush();
    app.update();
    // The setup of a build without live edits does not keep this.
    app.init_resource::<Base>();
    let picture = |app: &App, slot: Entity| {
        let node = app.world().get::<ImageNode>(slot)?;
        let image = app.world().resource::<Assets<Image>>().get(&node.image)?;
        Some((
            node.image.clone(),
            *image.data.as_ref()?.first_chunk::<4>()?,
        ))
    };
    let (handle, colour) = picture(&app, lock).ok_or("no lock")?;
    assert_eq!(colour, RED);
    assert!(picture(&app, store).is_none());

    let mut edit = |raw: &str| -> Result<(), String> {
        app.insert_resource(Inbox::holding(icons::read(raw)?));
        app.update();
        Ok(())
    };
    edit(r#"{"images/icon-locked.png":"mine/blue.png","slot/control-store":"mine/blue.png"}"#)?;
    assert_eq!(picture(&app, lock), Some((handle, BLUE)));
    assert_eq!(picture(&app, store).map(|(_, colour)| colour), Some(BLUE));
    Ok(())
}

#[test]
fn a_slot_without_its_picture_shows_its_text_again() -> TestResult {
    let folder = tempfile::tempdir()?;
    write(folder.path(), "images/icon-locked.png", &[RED; 8], 12)?;
    let mut app = App::new();
    app.insert_resource(Assets::<Image>::default())
        .insert_resource(LocalArt::at(folder.path()));
    install(&mut app);
    app.add_systems(Update, receive.run_if(resource_exists::<Inbox<Map>>));
    let mut commands = app.world_mut().commands();
    let slot = spawn(
        &mut commands,
        &default(),
        "bar-locked",
        "T",
        Vec2::splat(12.),
    );
    app.world_mut().flush();
    app.update();
    app.init_resource::<Base>()
        .insert_resource(Inbox::holding(icons::read(
            r#"{"images/icon-locked.png":""}"#,
        )?));
    app.update();
    let node = app.world().get::<ImageNode>(slot).ok_or("no slot")?;
    assert_eq!(
        (node.color, &node.image),
        (Color::NONE, &ImageNode::default().image)
    );
    let caption = app
        .world()
        .get::<Children>(slot)
        .and_then(|children| app.world().get::<Node>(*children.first()?))
        .ok_or("no caption")?;
    assert_eq!(caption.display, Display::Flex);
    Ok(())
}
