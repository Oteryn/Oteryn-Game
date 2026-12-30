//! The Store drawn from the player's own pictures, which these tests make in code.
use super::{super::art, *};
use crate::bevy_shell::{
    game_ui::parts::{LocalPicture, Picture},
    local_art::{LocalArt, tests::write},
};

/// The home of the Store with a service, which the server sends without a picture.
fn window(folder: Option<&std::path::Path>) -> Result<App, Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>();
    if let Some(folder) = folder {
        app.insert_resource(LocalArt::at(folder));
    }
    super::super::super::modal::install(&mut app);
    super::super::super::parts::install(&mut app);
    let (link, mut rx, outbox) = play_channel();
    outbox.bevy_store_initialize();
    link.store_set_open(true);
    assert_eq!(command(&mut rx)?.command_type, browse::COMMAND_TYPE);
    let mut page = page(250);
    page.products[0].offer.offer_key = "store:character-name-change".into();
    page.products[0].artwork = browse::Artwork::default();
    reply(
        &outbox,
        page.encode().map_err(|e| format!("{e:?}"))?,
        CommandStatus::Accepted,
    );
    let mut app = store_app(app, link)?;
    app.update();
    Ok(app)
}
/// The sizes of the pictures of the folder that are drawn.
fn drawn(app: &mut App) -> Vec<(f32, f32)> {
    app.world_mut()
        .query::<&ImageNode>()
        .iter(app.world())
        .filter_map(|image| image.rect)
        .map(|rect| (rect.width(), rect.height()))
        .collect()
}
fn service() -> Option<LocalPicture> {
    match art::product("store:character-name-change") {
        Picture::Local(picture, _) => Some(picture),
        _ => None,
    }
}

#[test]
fn the_folder_dresses_the_categories_and_a_service() -> ResultTest {
    let folder = tempfile::tempdir()?;
    let home = art::category("featured").ok_or("home")?;
    for picture in [home, art::FOLDED, service().ok_or("service")?] {
        write(folder.path(), picture.art)?;
    }
    let mut app = window(Some(folder.path()))?;
    let shown = drawn(&mut app);
    // The home, the folded cosmetics and the name change; the other files are absent.
    for size in [(13., 13.), (7., 7.), (64., 64.)] {
        assert!(shown.contains(&size), "{size:?} of {shown:?}");
    }
    assert!(text(&mut app).contains("Cosmetics"));
    Ok(())
}

#[test]
fn the_built_in_store_stays_without_the_folder() -> ResultTest {
    let mut app = window(None)?;
    assert_eq!(drawn(&mut app), vec![]);
    assert!(text(&mut app).contains("Cosmetics"));
    Ok(())
}

#[test]
fn only_a_certain_key_has_a_picture() {
    let file = |key| art::category(key).map(|picture| picture.art.file);
    assert_eq!(
        file("consumables.blessings"),
        Some("store/Category_Blessings.png")
    );
    assert_eq!(file("extras.useful-things"), None);
    assert_eq!(art::product("store:prey-wildcard"), Picture::Unknown);
}
