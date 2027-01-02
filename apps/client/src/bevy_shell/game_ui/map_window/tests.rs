use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, options_page::named, scenario},
        game_ui::{GameRegions, layout::LayoutStore},
        owner::HostOwner,
        ui::window_layout::LayoutReset,
    },
    combat_input::PlayCommand,
};
use bevy::prelude::*;
use oteryn_renderer::TileCoord;
use std::path::Path;

fn fitted(owner: &mut HostOwner) {
    let graphics = &mut owner.settings.preferences.graphics;
    graphics.fit_viewport = true;
    graphics.integer_scaling = false;
    graphics.even_scaling = false;
}

fn drawn(client: &mut Client) -> TestResult<Rect> {
    Ok(client
        .shown("the map window", |app| named(app, "map.window"))?
        .1)
}

/// The places of the docks around the map.
fn docks(client: &mut Client) -> TestResult<Vec<Rect>> {
    let regions = client.app.world().resource::<GameRegions>();
    let docks = [
        regions.minimap,
        regions.equipment,
        regions.bars,
        regions.chat,
    ];
    let mut places = Vec::new();
    for dock in docks {
        places.push(client.shown("a dock", |_| Some(dock))?.1);
    }
    Ok(places)
}

fn drag(client: &mut Client, handle: &str, by: Vec2) -> TestResult {
    let find = |app: &mut App| named(app, handle);
    let (_, place) = client.shown(handle, find)?;
    client.hold_drag_to((handle, find), place.center() + by)?;
    client.drop_held()
}

fn saved(path: &Path) -> Option<[i32; 4]> {
    LayoutStore::load(Some(path.to_owned()))
        .layout
        .bounds("map")
}

fn near(place: Rect, other: Rect, most: f32) -> bool {
    (place.min - other.min).abs().max_element() <= most
        && (place.max - other.max).abs().max_element() <= most
}

#[test]
fn the_map_is_resized_moved_saved_and_reset() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("layout.json");
        let mut client = Client::with_layout(
            SIZES[1],
            LayoutStore::load(Some(path.clone())),
            |owner, outbox| {
                fitted(owner);
                outbox.bevy_target_walk_selected();
                Ok(())
            },
        )?;
        let around = docks(&mut client)?;
        let whole = drawn(&mut client)?;

        // The edge follows the pointer, to a whole pixel of each of the 15 tiles in a row.
        drag(&mut client, "map.resize.e", Vec2::new(-300., 0.))?;
        let small = drawn(&mut client)?;
        let less = whole.width() - small.width();
        assert!((298. ..=332.).contains(&less), "{less} narrower");
        assert!(
            (small.width() / small.height() - 15. / 11.).abs() < 0.02,
            "the map lost its shape: {small:?}"
        );

        drag(&mut client, "map.move", Vec2::new(60., 30.))?;
        let moved = drawn(&mut client)?;
        let by = Vec2::new(60., 30.);
        let expected = Rect::from_corners(small.min + by, small.max + by);
        assert!(near(moved, expected, 2.), "{moved:?}, not {expected:?}");
        assert_eq!(docks(&mut client)?, around, "the docks moved");

        // A click finds the tile that the moved map shows there.
        let goal = TileCoord::new(103, 102);
        let point = client.tile_pixel(goal)?;
        assert!(moved.contains(point));
        client.click_world(point)?;
        let walked = client.command("walk", |command| match command {
            PlayCommand::TargetWalk(goal) => Some(goal),
            _ => None,
        })?;
        assert_eq!((walked.x, walked.y), (goal.x, goal.y));
        client.outbox.bevy_target_walk_no_path();

        let place = client
            .app
            .world()
            .resource::<LayoutStore>()
            .layout
            .bounds("map");
        assert!(place.is_some());
        client.wait("the saved place", |_| saved(&path) == place)?;
        drop(client);
        let mut again = Client::with_layout(
            SIZES[1],
            LayoutStore::load(Some(path.clone())),
            |owner, _| {
                fitted(owner);
                Ok(())
            },
        )?;
        let restored = drawn(&mut again)?;
        assert!(near(restored, moved, 2.), "{restored:?}, not {moved:?}");

        again.app.world_mut().trigger(LayoutReset);
        // The layout needs a frame for the border and one for the picture.
        again.wait("the map in its whole room", |app| {
            named(app, "map.window")
                .and_then(|entity| app.world().get::<ComputedNode>(entity))
                .is_some_and(|node| (node.size() - whole.size()).abs().max_element() <= 1.)
        })?;
        again.wait("the forgotten place", |_| saved(&path).is_none())?;
        Ok(())
    })
}
