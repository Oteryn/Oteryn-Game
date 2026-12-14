use oteryn_client_domain::{TileCoord, world::CELL_PX};
use oteryn_client_simulation::walk::Glide;
use std::time::Duration;

#[test]
fn continuing_a_walk_preserves_the_visual_position_and_uses_the_new_step_duration()
-> Result<(), &'static str> {
    let start = TileCoord::new(4, 5);
    let corner = TileCoord::new(5, 5);
    let end = TileCoord::new(5, 6);
    let first_duration = Duration::from_millis(400);
    let second_duration = Duration::from_millis(600);
    let first = Glide::new(start, corner, first_duration).ok_or("first adjacent step")?;
    let next = Glide::new(corner, end, second_duration).ok_or("second adjacent step")?;
    let tile_px = CELL_PX as f32;

    let continued = next.continuing(first, first_duration / 2);
    assert_eq!(continued.duration(), second_duration);
    assert_eq!(
        continued.offset(Duration::ZERO, tile_px),
        [-tile_px / 2.0, -tile_px]
    );
    assert_eq!(
        continued.offset(second_duration / 2, tile_px),
        [-tile_px / 4.0, -tile_px / 2.0]
    );
    assert_eq!(continued.offset(second_duration, tile_px), [0.0, 0.0]);
    Ok(())
}
