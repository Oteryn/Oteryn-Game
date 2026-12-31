//! The black edge of one pixel around every text that Tibia writes over the map.
//!
//! Bevy has no text outline, but each text may have one shadow. Four black copies behind the
//! text, each with a shadow, cover the eight pixels around it.
use bevy::prelude::*;

/// Where each copy stands, and where its shadow falls from there.
pub(super) const COPIES: [(Vec2, Vec2); 4] = [
    (Vec2::new(-1., -1.), Vec2::new(1., 0.)),
    (Vec2::new(1., -1.), Vec2::new(0., 1.)),
    (Vec2::new(1., 1.), Vec2::new(-1., 0.)),
    (Vec2::new(-1., 1.), Vec2::new(0., -1.)),
];
/// The height of a line of these texts, measured in Tibia's own window.
pub(super) const LINE_PX: f32 = 15.;

/// A copy of a text over the map, not a text of its own.
#[derive(Component)]
pub(super) struct Outline;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copies_and_their_shadows_cover_every_neighbour_once() {
        let mut covered: Vec<_> = COPIES
            .iter()
            .flat_map(|&(at, shadow)| [at, at + shadow])
            .map(|at| (at.x as i32, at.y as i32))
            .collect();
        covered.sort_unstable();
        let around: Vec<_> = (-1..=1)
            .flat_map(|x| (-1..=1).map(move |y| (x, y)))
            .filter(|&at| at != (0, 0))
            .collect();
        assert_eq!(covered, around);
    }
}
