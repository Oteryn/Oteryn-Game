//! The rose, the floor buttons, the marks and the full map under the mouse in the whole client.
use super::*;
use crate::bevy_shell::click_harness::{
    Client, SIZES, TestResult as ClientResult, options_page::named, scenario,
};
use bevy::text::EditableText;

/// The harness puts the player here.
const PLAYER: (i32, i32, i16) = (100, 100, 7);

fn press(client: &mut Client, name: &str) -> ClientResult {
    client.click(name, |app| named(app, name))
}

/// The tile in the middle of the minimap.
fn shown(client: &Client) -> ClientResult<(i32, i32, i16)> {
    let (x, y, floor, _, _) = camera(&client.app)?;
    Ok((x, y, floor))
}

fn image(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<MiniImage>>()
        .single(world)
        .ok()
}

#[test]
fn the_rose_pans_five_tiles_and_its_centre_returns_to_the_player_and_the_floor() -> ClientResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            assert_eq!(shown(&client)?, PLAYER);
            for (point, x, y) in [
                ("Rose N", 0, -5),
                ("Rose NE", 5, -5),
                ("Rose E", 5, 0),
                ("Rose SE", 5, 5),
                ("Rose S", 0, 5),
                ("Rose SW", -5, 5),
                ("Rose W", -5, 0),
                ("Rose NW", -5, -5),
            ] {
                press(&mut client, point)?;
                assert_eq!(
                    shown(&client)?,
                    (PLAYER.0 + x, PLAYER.1 + y, PLAYER.2),
                    "{point}"
                );
                press(&mut client, "Rose centre")?;
                assert_eq!(shown(&client)?, PLAYER, "the centre after {point}");
            }
            press(&mut client, "minimap-floor-down")?;
            press(&mut client, "minimap-floor-down")?;
            assert_eq!(shown(&client)?.2, 9);
            press(&mut client, "Rose centre")?;
            assert_eq!(shown(&client)?, PLAYER);
            press(&mut client, "minimap-floor-up")?;
            assert_eq!(shown(&client)?.2, 6);
        }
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

/// Shows the tile five to the east and one floor down, and right-clicks it.
fn open_mark(client: &mut Client, entry: &str) -> ClientResult {
    press(client, "Rose E")?;
    press(client, "minimap-floor-down")?;
    client.player_right_click("the minimap", image)?;
    client.choose(entry)?;
    client.wait("the window of the mark", |app| label(app).is_some())
}

#[test]
fn a_mark_stays_on_the_clicked_tile_after_a_restart() -> ClientResult {
    scenario(|| {
        let root = tempfile::tempdir()?;
        let start = || {
            Client::new(SIZES[0], |owner, _| {
                let play = owner.play.as_mut().ok_or("play")?;
                play.view.bind_test_minimap(root.path().to_owned());
                play.view
                    .navigate_minimap(crate::play::MinimapNavigation::Centre)?;
                Ok(())
            })
        };
        let mut client = start()?;
        open_mark(&mut client, "Create mark")?;
        press(&mut client, "Skull")?;
        client.option_type("the text of the mark", label, "cave")?;
        press(&mut client, "Save mark")?;
        client.wait("the closed window of the mark", |app| label(app).is_none())?;
        drop(client);

        let mut client = start()?;
        let owner = client.app.world().non_send::<HostOwner>();
        let marks = owner
            .play
            .as_ref()
            .ok_or("play")?
            .view
            .satellite_map(|_, marks| {
                marks
                    .iter()
                    .map(|mark| (mark.x, mark.y, mark.floor, mark.label.clone(), mark.color))
                    .collect::<Vec<_>>()
            });
        // Tibia numbers the icons from zero; the skull is the thirteenth.
        assert_eq!(
            marks,
            [(PLAYER.0 + 5, PLAYER.1, PLAYER.2 + 1, "cave".to_owned(), 12)]
        );
        open_mark(&mut client, "Edit mark")?;
        let field = label(&mut client.app).ok_or("the text of the mark")?;
        let text = client.app.world().get::<EditableText>(field);
        assert!(text.is_some_and(|text| text.value() == "cave"));
        Ok(())
    })
}

/// The player's sign on the full map.
fn player_sign(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, name)| (name.as_str() == "satellite_map.player").then_some(entity))
}

#[test]
fn the_full_map_opens_on_the_player_while_the_minimap_shows_another_place() -> ClientResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, _| Ok(()))?;
            press(&mut client, "Rose E")?;
            press(&mut client, "minimap-floor-down")?;
            {
                let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
                assert!(crate::bevy_shell::ui::toolbar::open_toolbar(
                    &mut owner,
                    crate::bevy_shell::ui::Control::Shortcut("map"),
                ));
            }
            let (_, sign) = client.shown("the player on the full map", player_sign)?;
            let (_, map) = client.shown("the full map", |app| {
                let sign = player_sign(app)?;
                app.world().get::<ChildOf>(sign).map(ChildOf::parent)
            })?;
            let at = (sign.min - map.min) / map.size();
            assert!(
                (at - Vec2::splat(0.5)).abs().max_element() < 0.01,
                "the player is at {at} of the full map"
            );
            client.shown("the player's floor in the title", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &Text)>()
                    .iter(world)
                    .find_map(|(entity, text)| {
                        text.0.starts_with("Satellite — floor 7 ").then_some(entity)
                    })
            })?;
        }
        Ok(())
    })
}
