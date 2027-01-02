//! The game window made larger while playing: the panels and the map's tiles move with it.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    combat_input::PlayCommand,
};
use oteryn_renderer::TileCoord;
use oteryn_session::ActorPosition;

/// The harness puts the player here; the map is centred on the player.
const PLAYER: TileCoord = TileCoord::new(100, 100);

/// The places of the docked panels and the map; none may cover another.
fn panels(client: &mut Client) -> TestResult<Vec<(&'static str, Rect)>> {
    let regions = client.app.world().resource::<GameRegions>();
    let entities = [
        ("map", regions.world),
        ("minimap", regions.minimap),
        ("equipment", regions.equipment),
        ("action bars", regions.bars),
        ("chat", regions.chat),
    ];
    let mut places = Vec::new();
    for (name, entity) in entities {
        let (_, place) = client.shown(name, |_| Some(entity))?;
        places.push((name, place));
    }
    for (index, (name, place)) in places.iter().enumerate() {
        for (other, area) in places.iter().skip(index + 1) {
            // Neighbours may share a rounded edge.
            let shared = place.intersect(*area).size();
            assert!(
                shared.min_element() <= 1.,
                "{name} {place:?} overlaps {other} {area:?}"
            );
        }
    }
    Ok(places)
}

/// The player's tile is in the middle of the map; returns the size of a tile.
fn centred_on_the_player(client: &mut Client, map: Rect) -> TestResult<f32> {
    let player = client.tile_pixel(PLAYER)?;
    let tile = client.tile_pixel(TileCoord::new(PLAYER.x + 1, PLAYER.y))?.x - player.x;
    assert!(tile > 0.);
    let off = (player - map.center()).abs();
    assert!(
        off.max_element() <= tile * 0.6,
        "the player at {player} is off the middle of {map:?}"
    );
    Ok(tile)
}

fn walk_goal(client: &mut Client, point: Vec2) -> TestResult<ActorPosition> {
    client.click_world(point)?;
    let goal = client.command("walk", |command| match command {
        PlayCommand::TargetWalk(goal) => Some(goal),
        _ => None,
    })?;
    // The player never moves here. An accepted walk would be asked for again after two seconds
    // and that request could pass for the next click's, so the server refuses each walk.
    client.outbox.bevy_target_walk_no_path();
    Ok(goal)
}

fn on_the_floor(tile: TileCoord) -> ActorPosition {
    ActorPosition {
        x: tile.x,
        y: tile.y,
        floor: 7,
    }
}

#[test]
fn a_larger_window_moves_the_panels_apart_and_clicks_the_tile_that_is_drawn_there() -> TestResult {
    scenario(|| {
        let [small, large] = SIZES;
        let mut client = Client::new(small, |_, outbox| {
            outbox.bevy_target_walk_selected();
            Ok(())
        })?;
        let before = panels(&mut client)?;
        let (_, map) = *before.first().ok_or("map")?;
        centred_on_the_player(&mut client, map)?;
        let first = TileCoord::new(103, 102);
        let old = client.tile_pixel(first)?;
        assert_eq!(walk_goal(&mut client, old)?, on_the_floor(first));

        client.resize(large)?;
        let after = panels(&mut client)?;
        let (_, map) = *after.first().ok_or("map")?;
        let edge = after
            .iter()
            .fold(Vec2::ZERO, |edge, (_, place)| edge.max(place.max));
        for (side, end, size) in [("right", edge.x, large[0]), ("bottom", edge.y, large[1])] {
            assert!(
                (end - size as f32).abs() <= 8.,
                "the panels end at {end}, the window's {side} edge is {size}"
            );
        }
        let tile = centred_on_the_player(&mut client, map)?;
        let second = TileCoord::new(98, 101);
        let new = client.tile_pixel(second)?;
        let moved = client.tile_pixel(first)?;
        assert!(
            moved.distance(old) > tile * 2.,
            "the window change must move the tiles for this test to mean anything"
        );
        assert_eq!(walk_goal(&mut client, new)?, on_the_floor(second));
        // The pixel of the first click shows another tile now.
        let there = walk_goal(&mut client, old)?;
        assert_ne!(there, on_the_floor(first));
        let drawn = client.tile_pixel(TileCoord::new(there.x, there.y))?;
        assert!(
            drawn.distance(old) <= tile * 0.75,
            "{there:?} is drawn at {drawn}, not at {old}"
        );
        Ok(())
    })
}
