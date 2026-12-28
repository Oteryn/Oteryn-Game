//! Core part of `gameplay_transport::bed_sleep_production`, moved unchanged from `oteryn-gameplay-dispatch-house`.

pub fn bed_part_reachable(
    position: crate::foundation::LocalPosition,
    part: crate::map::overlay::TilePos,
) -> bool {
    position.floor == -i16::from(part.floor)
        && position.x.abs_diff(i32::from(part.x)) <= 1
        && position.y.abs_diff(i32::from(part.y)) <= 1
}
