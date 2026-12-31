use oteryn_client::input::TargetKind;
use oteryn_client::map::MARKER_CELL;
use oteryn_client::play::{PlayView, Pushed};
use oteryn_renderer::TileCoord;
use oteryn_session::{ActorPosition, WorldObjectOverlayEntry};

#[test]
fn f_uiobjectoverlay_draws_current_floor_markers_and_selects_the_overlapping_actor()
-> Result<(), Box<dyn std::error::Error>> {
    let own = TileCoord::new(1, 0);
    let door = TileCoord::new(1, -1);
    let object = TileCoord::new(2, 0);
    let below = TileCoord::new(3, 0);
    let entry = |placement| WorldObjectOverlayEntry {
        content_generation: [7; 32],
        placement,
        state: b"oteryn:reference.state.closed".to_vec(),
        revision: 1,
    };
    let packed_key = |x: u32, floor: u8| {
        ((u64::from(x) << 32) | (u64::from(floor) << 8) | 1)
            .to_be_bytes()
            .to_vec()
    };
    // Crystal 201189f8 src/server/network/protocol/protocolgame.cpp:1820-1826
    // excludes below-surface placements for an observer above ground.
    let mut view = PlayView::new(
        own,
        0,
        &[
            entry(b"oteryn:cell/entry-door".to_vec()),
            entry(packed_key(2, 0)),
            entry(packed_key(3, 8)),
        ],
    )?;
    assert_eq!(view.marker_count(), 2);
    let scene = view.scene();
    let atlas = scene.atlas();
    let uv = atlas.uv_rect(MARKER_CELL)?;
    let position = |tile| scene.view().tile_to_screen(tile);
    for tile in [door, object] {
        assert_eq!(
            scene
                .sprites()
                .instances()
                .iter()
                .filter(|quad| { quad.position == position(tile) && quad.uv == uv })
                .count(),
            1
        );
    }
    assert!(
        !scene
            .sprites()
            .instances()
            .iter()
            .any(|quad| quad.position == position(below))
    );
    // The native placeholder uses the red-square cell documented in renderer/src/world.rs:36-57.
    let x = (uv[0] * atlas.width() as f32) as usize + atlas.cell_px() as usize / 2;
    let y = (uv[1] * atlas.height() as f32) as usize + atlas.cell_px() as usize / 2;
    let pixel = (y * atlas.width() as usize + x) * 4;
    assert_eq!(&atlas.rgba()[pixel..pixel + 4], &[220, 40, 40, 255]);

    let marked = |view: &PlayView, tile| view.scene().clone().select_tile(tile);
    assert_eq!(
        marked(&view, door)?.map(|target| target.kind),
        Some(TargetKind::Object)
    );
    // A plain click walks there and selects only actors, as in OTClient.
    view.click(door)?;
    assert_eq!(view.scene().target(), None);
    view.apply_pushed(&Pushed {
        own: Some(ActorPosition {
            x: object.x,
            y: object.y,
            floor: 0,
        }),
        ..Pushed::default()
    })?;
    // Crystal 201189f8 src/items/tile.cpp:353-364 selects a visible creature before an item.
    view.click(object)?;
    assert_eq!(
        view.scene().target().map(|target| target.kind),
        Some(TargetKind::Entity)
    );

    view.apply_pushed(&Pushed {
        own: Some(ActorPosition {
            x: object.x,
            y: object.y,
            floor: 8,
        }),
        ..Pushed::default()
    })?;
    assert_eq!(view.marker_count(), 1);
    assert_eq!(
        marked(&view, below)?.map(|target| (target.kind, target.tile)),
        Some((TargetKind::Object, below))
    );
    Ok(())
}
