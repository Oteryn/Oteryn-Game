//! The menu of a right click on the minimap, against OTClient's `uiminimap.lua`.
use super::*;
use crate::bevy_shell::click_harness::{
    Client, SIZES, TestResult as ClientResult, options_page::named, scenario,
};

fn image(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<MiniImage>>()
        .iter(world)
        .next()
}

fn marks(client: &Client) -> ClientResult<usize> {
    let owner = client.app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    Ok(play.view.satellite_map(|_, marks| marks.len()))
}

#[test]
fn a_right_click_creates_a_mark_and_a_second_one_deletes_it() -> ClientResult {
    scenario(|| {
        for size in SIZES {
            let root = tempfile::tempdir()?;
            let mut client = Client::new(size, |owner, _| {
                let play = owner.play.as_mut().ok_or("play")?;
                play.view.bind_test_minimap(root.path().to_owned());
                // The map stands on the player before the first click, as after a login.
                play.view
                    .navigate_minimap(crate::play::MinimapNavigation::Centre)?;
                Ok(())
            })?;
            client.player_right_click("the minimap", image)?;
            assert_eq!(client.menu_rows(), ["Create mark"]);
            assert!(
                named(&mut client.app, "Save mark").is_none(),
                "the window opened with the menu"
            );
            client.choose("Create mark")?;
            client.click("Save mark", |app| named(app, "Save mark"))?;
            client.wait("the closed window of the mark", |app| {
                named(app, "Save mark").is_none()
            })?;
            assert_eq!(marks(&client)?, 1);

            client.player_right_click("the mark", image)?;
            assert_eq!(client.menu_rows(), ["Delete mark", "Edit mark"]);
            client.choose("Delete mark")?;
            assert_eq!(marks(&client)?, 0);
            assert!(client.menu_rows().is_empty());
        }
        Ok(())
    })
}
