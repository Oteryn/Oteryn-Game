//! The minimap of OTClient under the mouse: `uiminimap.lua` and `game_minimap/minimap.lua`.
use super::*;
use crate::bevy_shell::click_harness::{
    Client, SIZES, TestResult as ClientResult, options_page::named, scenario,
};
use oteryn_session::{
    ActorPosition, AppliedDelta, CommandStatus, StepDisposition, StepOutcome,
    WorldSpatialObservation,
};

const PLAYER: (i32, i32, i16) = (100, 100, 7);

fn image(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<MiniImage>>()
        .single(world)
        .ok()
}

fn shown(client: &Client) -> ClientResult<(i32, i32, i16)> {
    let (x, y, floor, _, _) = camera(&client.app)?;
    Ok((x, y, floor))
}

/// The server moves the player to this column of the same row.
fn step(client: &mut Client, revision: u64, x: i32) -> ClientResult {
    let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
    let view = &mut owner.play.as_mut().ok_or("play")?.view;
    view.apply(&StepOutcome {
        command_id: revision,
        status: CommandStatus::Accepted,
        disposition: StepDisposition::Moved,
        step_wait_ms: 1,
        result_server_sequence: revision,
        world_spatial_delta: Some(AppliedDelta {
            server_sequence: revision + 1,
            base_revision: revision,
            new_revision: revision + 1,
            value: WorldSpatialObservation {
                content_generation: [0; 32],
                actor_position: ActorPosition {
                    x,
                    y: PLAYER.1,
                    floor: PLAYER.2,
                },
            },
        }),
        world_object_overlay_delta: None,
        gate_message_id: None,
    })?;
    client.app.update();
    Ok(())
}

/// `onPositionChange`.
#[test]
fn the_minimap_returns_to_the_player_with_the_next_step_unless_it_is_dragged() -> ClientResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        client.click("Rose E", |app| named(app, "Rose E"))?;
        client.click("floor down", |app| named(app, "minimap-floor-down"))?;
        assert_eq!(shown(&client)?, (101, 100, 8));
        step(&mut client, 1, 101)?;
        assert_eq!(shown(&client)?, (101, 100, 7));

        let (_, place) = client.shown("the minimap", image)?;
        client.hold_drag_to(("the minimap", image), place.center() + Vec2::new(24., 0.))?;
        let dragged = shown(&client)?;
        assert!(dragged.0 < 101, "the drag shows {dragged:?}");
        step(&mut client, 2, 102)?;
        assert_eq!(shown(&client)?, dragged, "a step moved the held map");
        client.drop_held()?;
        client.app.update();
        assert_eq!(shown(&client)?, dragged);
        step(&mut client, 3, 103)?;
        assert_eq!(shown(&client)?, (103, 100, 7));
        Ok(())
    })
}

/// `addFlag` gives each flag its description as tooltip, `onFlagMouseRelease` deletes it.
#[test]
fn a_mark_tells_its_description_and_its_menu_deletes_it() -> ClientResult {
    scenario(|| {
        let root = tempfile::tempdir()?;
        let mut client = Client::new(SIZES[0], |owner, _| {
            let play = owner.play.as_mut().ok_or("play")?;
            play.view.bind_test_minimap(root.path().to_owned());
            Ok(play
                .view
                .navigate_minimap(crate::play::MinimapNavigation::Centre)?)
        })?;
        // A mark is met only on its own shape, so it goes where the pointer stands.
        client.reach("the minimap", image)?;
        let map = image(&mut client.app).ok_or("the minimap")?;
        let cursor = client
            .app
            .world()
            .get::<bevy::ui::RelativeCursorPosition>(map);
        let point = cursor
            .and_then(|cursor| cursor.normalized)
            .ok_or("cursor")?;
        let pixel = ((point + Vec2::splat(0.5)) * SIZE.as_vec2()).as_ivec2();
        {
            let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
            let view = &mut owner.play.as_mut().ok_or("play")?.view;
            let at = view
                .minimap_position(pixel.x, pixel.y)
                .ok_or("no tile under the pointer")?;
            view.edit_minimap_marker(at, "Depot".into(), 0)?;
        }
        assert_eq!(client.tooltip_of("the minimap", image)?, "Depot");
        client.player_right_click("the minimap", image)?;
        client.choose("Delete mark")?;
        client.wait("no mark", |app| {
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .is_some_and(|play| play.view.satellite_map(|_, marks| marks.is_empty()))
        })?;

        // A click beside the menu closes it and creates nothing.
        client.player_right_click("the minimap", image)?;
        assert_eq!(client.menu_rows(), ["Create mark"]);
        client.player_click_at(Vec2::splat(4.))?;
        assert!(client.menu_rows().is_empty());
        assert!(named(&mut client.app, "Save mark").is_none());
        Ok(())
    })
}

/// Far out a mark covers many tiles, and each pixel of it is still that mark.
#[test]
fn a_remembered_mark_of_a_map_that_is_zoomed_out_is_met_on_every_pixel() -> ClientResult {
    const CAMP: (i32, i32, i16) = (108, 104, 7);
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, _| {
            let play = owner.play.as_mut().ok_or("play")?;
            enable_live_minimap(&mut play.view)?;
            let mut preferences = play.view.preferences().clone();
            preferences.minimap.add_mark(crate::play::MinimapMark {
                x: CAMP.0,
                y: CAMP.1,
                floor: CAMP.2,
                label: "Imported camp".into(),
            })?;
            owner.settings.apply(preferences.clone());
            Ok(play.view.set_preferences(preferences)?)
        })?;
        for _ in 0..2 {
            client.click("zoom out", |app| named(app, "minimap-zoom-out"))?;
        }
        assert_eq!(camera(&client.app)?.3, 4);
        let pixels: Vec<_> = {
            let owner = client.app.world().non_send::<HostOwner>();
            let view = &owner.play.as_ref().ok_or("play")?.view;
            let all = (0..SIZE.y as i32).flat_map(|y| (0..SIZE.x as i32).map(move |x| (x, y)));
            let drawn: Vec<_> = all
                .filter(|(x, y)| view.minimap_mark_label(*x, *y).is_some())
                .collect();
            for (x, y) in &drawn {
                assert_eq!(view.minimap_position(*x, *y), Some(CAMP), "{x}, {y}");
            }
            drawn
        };
        assert_eq!(pixels.len(), 16);
        let (_, place) = client.shown("the minimap", image)?;
        for (x, y) in [pixels[0], pixels[15]] {
            let part = (Vec2::new(x as f32, y as f32) + 0.5) / SIZE.as_vec2();
            client.player_right_click_at(place.min + part * place.size())?;
            assert_eq!(client.menu_rows(), ["Delete mark", "Edit mark"]);
            client.player_click_at(Vec2::splat(4.))?;
        }
        Ok(())
    })
}

#[test]
fn a_click_on_another_floor_says_that_there_is_no_way() -> ClientResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, _| {
            enable_live_minimap(&mut owner.play.as_mut().ok_or("play")?.view)
        })?;
        client.click("floor down", |app| named(app, "minimap-floor-down"))?;
        client.drain();
        client.click("the minimap", image)?;
        client.option_reads("There is no way.")?;
        while let Ok(command) = client.commands.try_recv() {
            assert!(!matches!(
                command,
                crate::combat_input::PlayCommand::TargetWalk(_)
            ));
        }
        Ok(())
    })
}

/// `openCyclopediaMap`.
#[test]
fn the_full_map_button_opens_the_map_of_the_cyclopedia() -> ClientResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        assert!(client.link()?.cyclopedia_atlas_panel().is_none());
        client.click("the full map", |app| named(app, "minimap-full-map"))?;
        client.wait("the map of the Cyclopedia", |app| {
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .is_some_and(|play| play.link.cyclopedia_atlas_panel().is_some())
        })
    })
}
