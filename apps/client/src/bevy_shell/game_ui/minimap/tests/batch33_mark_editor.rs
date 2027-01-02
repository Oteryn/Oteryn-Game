//! The mark window opened by its key: the icon and the text of a mark, across restarts.
use super::*;
use crate::bevy_shell::click_harness::{
    Client, SIZES, TestResult as ClientResult, options_page::named, scenario,
};
use bevy::{
    input::{ButtonState, keyboard::Key},
    text::EditableText,
};
use std::path::Path;

/// The harness puts the player here.
const PLAYER: (i32, i32, i16) = (100, 100, 7);

fn started(root: &Path) -> ClientResult<Client> {
    Client::new(SIZES[0], |owner, _| {
        let play = owner.play.as_mut().ok_or("play")?;
        play.view.bind_test_minimap(root.to_owned());
        Ok(())
    })
}

/// The text field of the mark's window.
fn label(app: &mut App) -> Option<Entity> {
    let save = named(app, "Save mark")?;
    let world = app.world();
    let window = world.get::<ChildOf>(save)?.parent();
    world
        .get::<Children>(window)?
        .iter()
        .find(|child| world.get::<EditableText>(*child).is_some())
}

/// Presses the key of `Misc.: Create Mark` and waits for this text and this icon.
fn open(client: &mut Client, text: &str, icon: &str) -> ClientResult {
    client.press_chord("Alt+Shift+M")?;
    client.wait("the window of the mark", |app| {
        label(app)
            .and_then(|field| app.world().get::<EditableText>(field))
            .is_some_and(|field| field.value() == text)
    })?;
    client.option_reads(&format!("Icon: {icon}"))
}

fn save(client: &mut Client, text: &str, icon: &str) -> ClientResult {
    client.click(icon, |app| named(app, icon))?;
    client.option_type("the text of the mark", label, text)?;
    client.click("Save mark", |app| named(app, "Save mark"))?;
    client.wait("the closed window of the mark", |app| label(app).is_none())
}

type Saved = ((i32, i32, i16), String, u8);

fn marks(client: &Client) -> ClientResult<Vec<Saved>> {
    let owner = client.app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    Ok(play.view.satellite_map(|_, marks| {
        marks
            .iter()
            .map(|mark| {
                let at = (mark.x, mark.y, mark.floor);
                (at, mark.label.clone(), mark.color)
            })
            .collect()
    }))
}

/// Tibia numbers the icons from zero: the skull is the thirteenth and the flag the tenth.
#[test]
fn a_mark_made_and_changed_by_its_key_is_the_same_after_each_restart() -> ClientResult {
    scenario(|| {
        let root = tempfile::tempdir()?;
        let mut client = started(root.path())?;
        open(&mut client, "", "Tick")?;
        save(&mut client, "cave", "Skull")?;
        drop(client);

        let mut client = started(root.path())?;
        assert_eq!(marks(&client)?, [(PLAYER, "cave".to_owned(), 12)]);
        open(&mut client, "cave", "Skull")?;
        save(&mut client, "den", "Flag")?;
        drop(client);

        let mut client = started(root.path())?;
        assert_eq!(marks(&client)?, [(PLAYER, "den".to_owned(), 9)]);
        open(&mut client, "den", "Flag")
    })
}

/// `uiminimap.lua:createFlagWindow` gives the window an Enter that does what its OK does.
#[test]
fn enter_in_the_text_saves_the_mark() -> ClientResult {
    scenario(|| {
        let root = tempfile::tempdir()?;
        let mut client = started(root.path())?;
        open(&mut client, "", "Tick")?;
        client.option_type("the text of the mark", label, "cave")?;
        for state in [ButtonState::Pressed, ButtonState::Released] {
            client.key(KeyCode::Enter, Key::Enter, state)?;
        }
        client.wait("the closed window of the mark", |app| label(app).is_none())?;
        assert_eq!(marks(&client)?, [(PLAYER, "cave".to_owned(), 0)]);
        Ok(())
    })
}
