//! The pointer, the wheel and the navigation over the map.
use super::*;

/// The middle of the map area and the physical pixels of one of its own pixels.
fn middle(client: &mut Client) -> TestResult<(Vec2, f32)> {
    let (entity, place) = client.shown("the map", |app| named(app, VIEW))?;
    let node = client
        .app
        .world()
        .get::<ComputedNode>(entity)
        .ok_or("map size")?;
    Ok((place.center(), 1. / node.inverse_scale_factor()))
}
fn walk(client: &mut Client) -> TestResult<oteryn_session::ActorPosition> {
    client.command("walk", |command| match command {
        PlayCommand::TargetWalk(at) => Some(at),
        _ => None,
    })
}
fn walking(size: [u32; 2]) -> TestResult<Client> {
    with(size, |outbox| outbox.bevy_target_walk_selected())
}
fn no_walk(client: &mut Client) -> TestResult {
    for _ in 0..5 {
        client.app.update();
        while let Ok(command) = client.commands.try_recv() {
            if matches!(command, PlayCommand::TargetWalk(_)) {
                return Err(format!("unexpected {command:?}").into());
            }
        }
    }
    Ok(())
}

/// A press that moves the map walks nowhere, and the next click walks to the tile it is on.
#[test]
fn dragging_moves_the_map_and_a_click_walks_there() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = walking(size)?;
            let (centre, scale) = middle(&mut client)?;
            client.point_at(centre)?;
            client.hold(ButtonState::Pressed)?;
            // The first zoom shows a tile on two pixels.
            for step in 1..=4_u8 {
                let moved = Vec2::new(-20., 12.) * scale * f32::from(step) / 4.;
                client.point_at(centre + moved)?;
            }
            client.hold(ButtonState::Released)?;
            at(&mut client, (110, 94), 7)?;
            no_walk(&mut client)?;

            // Within the 12 tiles the server walks at once; farther away only explored ground
            // leads.
            client.player_click_at(centre + Vec2::new(-4., 4.) * scale)?;
            let target = walk(&mut client)?;
            assert!(
                (target.x - 108).abs() <= 1 && (target.y - 96).abs() <= 1 && target.floor == 7,
                "{target:?}"
            );
            // Another floor is out of reach.
            press(&mut client, Control::Floor(-1))?;
            client.player_click_at(centre)?;
            no_walk(&mut client)?;
        }
        Ok(())
    })
}

#[test]
fn the_wheel_zooms_and_with_ctrl_changes_the_floor() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            let map = |app: &mut App| named(app, VIEW);
            assert_eq!(state(&client).zoom, 1);
            for zoom in [2, 3, 4, 5, 5] {
                client.wheel_over("the map", map, 1.)?;
                assert_eq!(state(&client).zoom, zoom);
            }
            for zoom in [4, 3, 2, 1, 0, -1, -1] {
                client.wheel_over("the map", map, -1.)?;
                assert_eq!(state(&client).zoom, zoom);
            }
            client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Pressed)?;
            client.wheel_over("the map", map, 1.)?;
            assert_eq!((state(&client).zoom, state(&client).floor), (-1, 8));
            client.wheel_over("the map", map, -1.)?;
            client.wheel_over("the map", map, -1.)?;
            assert_eq!((state(&client).zoom, state(&client).floor), (-1, 6));
            client.key(KeyCode::ControlLeft, Key::Control, ButtonState::Released)?;
        }
        Ok(())
    })
}

#[test]
fn the_rose_moves_the_map_and_its_buttons_zoom() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = tab(size)?;
            let (mut x, mut y) = (100, 100);
            for (point, by) in [
                ("n", (0, -1)),
                ("ne", (1, -1)),
                ("e", (1, 0)),
                ("e", (1, 0)),
                ("se", (1, 1)),
                ("s", (0, 1)),
                ("s", (0, 1)),
                ("sw", (-1, 1)),
                ("w", (-1, 0)),
                ("nw", (-1, -1)),
            ] {
                client.option_click(&format!("cyclopedia.map.rose.{point}"))?;
                (x, y) = (x + 5 * by.0, y + 5 * by.1);
                assert_eq!(state(&client).camera, (x, y), "{point}");
            }
            client.option_click("cyclopedia.map.zoom.in")?;
            assert_eq!(state(&client).zoom, 2);
            for _ in 0..3 {
                client.option_click("cyclopedia.map.zoom.out")?;
            }
            assert_eq!(state(&client).zoom, -1);
            // A pixel now shows two tiles.
            client.option_click("cyclopedia.map.rose.n")?;
            assert_eq!(state(&client).camera, (x, y - 10));
            client.option_click("cyclopedia.map.floor.down")?;
            assert_eq!(state(&client).floor, 8);
            for _ in 0..2 {
                client.option_click("cyclopedia.map.floor.up")?;
            }
            assert_eq!(state(&client).floor, 6);
        }
        Ok(())
    })
}

#[test]
fn the_map_goes_along_with_the_player() -> TestResult {
    scenario(|| {
        let mut client = tab(SIZES[0])?;
        client.option_click("cyclopedia.map.rose.n")?;
        at(&mut client, (100, 95), 7)?;
        moved(&client, 1, 101, 100, 7);
        at(&mut client, (101, 100), 7)?;
        moved(&client, 2, 101, 100, 8);
        at(&mut client, (101, 100), 8)
    })
}

/// A mark walks to its own tile; the right button opens its editor.
#[test]
fn a_mark_can_be_walked_to_and_edited() -> TestResult {
    fn flag(app: &mut App) -> Option<Entity> {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<overlay::Flag>>()
            .iter(world)
            .next()
    }
    scenario(|| {
        for size in SIZES {
            let mut client = walking(size)?;
            mark(&mut client, (110, 108, 7), "Depot", 5)?;
            press(&mut client, Control::Mark(5))?;
            let find = |app: &mut App| flag(app);
            client.wait("the mark", |app| flag(app).is_some())?;
            let (_, place) = client.shown("the mark", find)?;
            // Away from the middle of the mark another tile lies under the pointer.
            client.player_click_at(place.center() + place.size() * 0.3)?;
            let target = walk(&mut client)?;
            assert_eq!((target.x, target.y, target.floor), (110, 108, 7));
            client.player_right_click_low("the mark", find)?;
            client.wait("the mark editor", |app| {
                has_text(app, "Map mark: 110, 108, floor 7")
            })?;
            // The click belongs to the map, not to the window behind it.
            assert!(!has_text(&mut client.app, "Reset window layout"));
        }
        Ok(())
    })
}
