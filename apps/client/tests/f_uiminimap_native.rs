use oteryn_client::play::{MinimapNavigation, PlayView, Pushed};
use oteryn_renderer::world::{BLACK_CELL, TARGET_CELL};
use oteryn_renderer::{BatchError, TileCoord};
use oteryn_session::ActorPosition;
use oteryn_session::world_map::{MapTile, MapViewHeader, WorldMapViewSnapshot};

#[test]
fn minimap_fog_and_player_marker_follow_the_zoomed_floor_projection() -> Result<(), BatchError> {
    // TibiaWiki Automap, Legend and Actions: undiscovered cells are black,
    // and the player marker follows movement on the selected floor.
    // https://tibia.fandom.com/wiki/Automap#Legend
    let origin = ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    let mut play = PlayView::new(TileCoord::new(origin.x, origin.y), origin.floor, &[])?;
    play.set_live_map(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 1,
            origin,
            first_visible_floor: 6,
        },
        tiles: vec![MapTile {
            position: origin,
            items: vec![],
            more: false,
            ground_speed: 100,
        }],
    })?;
    play.navigate_minimap(MinimapNavigation::ZoomOut)?;
    play.navigate_minimap(MinimapNavigation::ZoomOut)?;
    play.navigate_minimap(MinimapNavigation::Pan(-1, 1))?;
    assert_eq!(play.minimap_camera(), (96, 204, 7, 4, false));

    let atlas = play.scene().atlas();
    assert_eq!(&atlas.rgba()[..4], &[0, 0, 0, 255]);
    let fog = atlas.uv_rect(BLACK_CELL)?;
    let marker = atlas.uv_rect(TARGET_CELL)?;
    let quads = play.scene().sprites().instances();
    assert_eq!(
        quads
            .iter()
            .filter(|q| q.position == [60., 48.] && q.size == [4.; 2])
            .map(|q| q.uv)
            .collect::<Vec<_>>(),
        [fog],
    );
    let last = quads.last().ok_or(BatchError::InvalidView)?;
    assert_eq!(
        (last.position, last.size, last.uv),
        ([60., 40.], [12.; 2], marker)
    );

    play.apply_pushed(&Pushed {
        own: Some(ActorPosition { x: 99, ..origin }),
        ..Pushed::default()
    })?;
    // A step of the player shows the player again: OTClient `minimap.lua` `onPositionChange`.
    assert_eq!(play.minimap_camera(), (99, 200, 7, 4, true));
    let moved = play
        .scene()
        .sprites()
        .instances()
        .last()
        .ok_or(BatchError::InvalidView)?;
    assert_eq!(
        (moved.position, moved.size, moved.uv),
        ([56., 44.], [12.; 2], marker)
    );

    play.navigate_minimap(MinimapNavigation::Pan(-1, 1))?;
    assert_eq!(play.minimap_camera(), (95, 204, 7, 4, false));
    let panned = play
        .scene()
        .sprites()
        .instances()
        .last()
        .ok_or(BatchError::InvalidView)?;
    assert_eq!(
        (panned.position, panned.size, panned.uv),
        ([60., 40.], [12.; 2], marker)
    );

    play.navigate_minimap(MinimapNavigation::FloorUp)?;
    assert_eq!(play.minimap_camera(), (95, 204, 6, 4, false));
    assert!(
        !play
            .scene()
            .sprites()
            .instances()
            .iter()
            .any(|q| q.size == [12.; 2] && q.uv == marker)
    );
    play.navigate_minimap(MinimapNavigation::Centre)?;
    assert_eq!(play.minimap_camera(), (99, 200, 7, 4, true));
    let last = play
        .scene()
        .sprites()
        .instances()
        .last()
        .ok_or(BatchError::InvalidView)?;
    assert_eq!(
        (last.position, last.size, last.uv),
        ([56., 44.], [12.; 2], marker)
    );
    Ok(())
}
