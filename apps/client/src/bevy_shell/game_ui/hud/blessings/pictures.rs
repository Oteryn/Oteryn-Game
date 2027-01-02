//! The blessings panel with and without the player's own pictures.
use super::{super::*, TestResult};
use crate::bevy_shell::{game_ui::parts::probe, local_art::tests::write};

/// The shown Store pictures, and whether the word of the button shows.
fn store(folder: &std::path::Path) -> TestResult<(usize, bool)> {
    let (mut app, _commands, _outbox) =
        super::super::super::tests::app().map_err(|error| error.to_string())?;
    probe::install(&mut app, folder);
    app.update();
    let shown = probe::cells(&mut app, STORE).len();
    let world = app.world_mut();
    let button = world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, name)| (name.as_str() == "blessings.store").then_some(entity))
        .ok_or("Store button")?;
    let word = world
        .query_filtered::<(&ChildOf, &Node), With<Text>>()
        .iter(world)
        .find_map(|(parent, node)| (parent.parent() == button).then_some(node.display))
        .ok_or("Store word")?;
    Ok((shown, word != Display::None))
}

#[test]
fn the_store_button_of_the_blessings_is_the_players_picture() -> TestResult {
    let folder = tempfile::tempdir()?;
    write(folder.path(), STORE).map_err(|error| error.to_string())?;
    assert_eq!(store(folder.path())?, (1, false));
    Ok(())
}

#[test]
fn without_the_folder_the_blessings_keep_the_word_store() -> TestResult {
    let folder = tempfile::tempdir()?;
    assert_eq!(store(folder.path())?, (0, true));
    Ok(())
}
