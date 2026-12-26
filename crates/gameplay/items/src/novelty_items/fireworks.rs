//! The special fireworks of Crystal 201189f8
//! data-global/scripts/actions/other/special_firework_rocket.lua:1-191.
//!
//! The receipt takes the rocket from its tile. What follows is only a show: the burning rocket
//! lies there for ten seconds, then its picture appears tile by tile.

/// special_firework_rocket.lua:2: the rocket while it burns.
pub const BURNING_ROCKET: u16 = 30_329;
pub const BURN_MS: u32 = 10_000;
pub const IN_A_CONTAINER: &str = "You can't use this item in a container.";
/// special_firework_rocket.lua:3 and :178.
const RANDOM_STEPS: u8 = 5;
const STEP_MS: u32 = 100;

/// data/scripts/lib/register_spells.lua:263-271.
const CIRCLE_3: [&str; 7] = [
    "0011100", "0111110", "1111111", "1111111", "1111111", "0111110", "0011100",
];
/// data/scripts/lib/register_spells.lua:338-350.
const CIRCLE_5: [&str; 11] = [
    "00000000000",
    "00001110000",
    "00011111000",
    "00111111100",
    "01111111110",
    "01111111110",
    "01111111110",
    "00111111100",
    "00011111000",
    "00001110000",
    "00000000000",
];
/// data/scripts/lib/register_spells.lua:352-366.
const CIRCLE_6: [&str; 13] = [
    "0000001000000",
    "0000011100000",
    "0000111110000",
    "0001111111000",
    "0011111111100",
    "0111111111110",
    "1111111111111",
    "0111111111110",
    "0011111111100",
    "0001111111000",
    "0000111110000",
    "0000011100000",
    "0000001000000",
];
/// special_firework_rocket.lua:59-69.
const HEART: [&str; 9] = [
    "0011100011100",
    "0111110111110",
    "1111111111111",
    "0111111111110",
    "0011111111100",
    "0001111111000",
    "0000111110000",
    "0000011100000",
    "0000001000000",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    Instant,
    Random,
    /// From the centre outwards.
    Rings,
}

#[derive(Debug)]
pub struct SpecialFirework {
    id: u32,
    area: &'static [&'static str],
    pub effect: u16,
    order: Order,
}

/// One effect of the picture, counted from the tile of the rocket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spark {
    pub dx: i32,
    pub dy: i32,
    pub after_ms: u32,
}

const fn rocket(
    id: u32,
    area: &'static [&'static str],
    effect: u16,
    order: Order,
) -> SpecialFirework {
    SpecialFirework {
        id,
        area,
        effect,
        order,
    }
}

/// special_firework_rocket.lua:5-111; effect numbers of src/utils/utils_definitions.hpp:60-199.
static ROCKETS: [SpecialFirework; 11] = [
    rocket(37_448, &CIRCLE_5, 5, Order::Random),
    rocket(37_450, &CIRCLE_5, 214, Order::Rings),
    rocket(37_451, &CIRCLE_6, 184, Order::Random),
    rocket(37_452, &CIRCLE_6, 181, Order::Rings),
    rocket(37_453, &CIRCLE_5, 54, Order::Rings),
    rocket(37_454, &HEART, 36, Order::Instant),
    rocket(37_455, &CIRCLE_3, 206, Order::Rings),
    rocket(37_456, &CIRCLE_5, 73, Order::Random),
    rocket(37_458, &CIRCLE_5, 234, Order::Random),
    rocket(37_459, &CIRCLE_5, 233, Order::Random),
    rocket(37_460, &CIRCLE_6, 37, Order::Random),
];

pub fn special_firework(id: u32) -> Option<&'static SpecialFirework> {
    ROCKETS.iter().find(|rocket| rocket.id == id)
}

pub fn is_special_firework(key: &str) -> bool {
    key.strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse().ok())
        .is_some_and(|id| special_firework(id).is_some())
}

pub(super) fn ids() -> impl Iterator<Item = u32> {
    ROCKETS.iter().map(|rocket| rocket.id)
}

impl SpecialFirework {
    /// special_firework_rocket.lua:122-134 and :155-182. `draw` gives any number.
    pub fn sparks(&self, mut draw: impl FnMut() -> u8) -> Vec<Spark> {
        let middle = |size: usize| i32::try_from(size / 2).unwrap_or(0);
        let rings = middle(self.area.len()) + 1;
        let mut sparks = Vec::new();
        for (dy, row) in (-middle(self.area.len())..).zip(self.area) {
            for (dx, cell) in (-middle(row.len())..).zip(row.bytes()) {
                if cell == b'0' {
                    continue;
                }
                let ring = dx.abs().max(dy.abs());
                let steps = match self.order {
                    Order::Instant => 1,
                    Order::Rings => u32::try_from(ring + 2).unwrap_or(1),
                    Order::Random => {
                        // The donor paints a square per ring, the small one first, and paints
                        // every tile that drew a one again with the next square.
                        let mut value = 1;
                        for _ in ring..rings {
                            if value == 1 {
                                value = 1 + draw() % RANDOM_STEPS;
                            }
                        }
                        u32::from(value)
                    }
                };
                sparks.push(Spark {
                    dx,
                    dy,
                    after_ms: steps * STEP_MS,
                });
            }
        }
        sparks
    }
}

pub(super) const DONOR: &str =
    "data-global/scripts/actions/other/special_firework_rocket.lua:136-186";

/// Whether the rocket may start: it has to lie on a tile.
pub(super) fn may_start(id: u32, on_ground: bool) -> bool {
    on_ground || special_firework(id).is_none()
}

#[cfg(test)]
mod tests {
    use super::super::item_uses;
    use super::*;
    use std::collections::BTreeSet;

    fn sparks(id: u32, draw: impl FnMut() -> u8) -> Vec<Spark> {
        special_firework(id).map_or_else(Vec::new, |rocket| rocket.sparks(draw))
    }

    fn after(sparks: &[Spark], dx: i32, dy: i32) -> Option<u32> {
        sparks
            .iter()
            .find(|spark| (spark.dx, spark.dy) == (dx, dy))
            .map(|spark| spark.after_ms)
    }

    #[test]
    fn every_special_firework_is_one_novelty_that_starts_only_on_the_ground() {
        for id in ids() {
            assert!(item_uses::rule(id).is_some(), "{id}");
            assert!(may_start(id, true) && !may_start(id, false), "{id}");
            assert!(is_special_firework(&format!("oteryn:item.tibia.i{id}")));
        }
        assert_eq!(ids().collect::<BTreeSet<_>>().len(), 11);
        assert!(!is_special_firework("oteryn:item.tibia.i6576"));
        assert!(may_start(6576, false));
    }

    #[test]
    fn rings_open_from_the_centre() {
        let ghosts = sparks(37_455, || 0);
        assert_eq!(ghosts.len(), 37);
        assert_eq!(after(&ghosts, 0, 0), Some(200));
        assert_eq!(after(&ghosts, 1, -1), Some(300));
        assert_eq!(after(&ghosts, 3, 0), Some(500));
        assert_eq!(after(&ghosts, 3, 3), None);
        assert_eq!(after(&sparks(37_452, || 0), 0, 6), Some(800));
    }

    #[test]
    fn a_heart_appears_at_once() {
        let heart = sparks(37_454, || 0);
        assert!(heart.iter().all(|spark| spark.after_ms == 100));
        assert_eq!(after(&heart, 0, 4), Some(100), "the tip");
        assert_eq!(after(&heart, 0, -4), None, "the notch");
        assert_eq!(after(&heart, 6, -2), Some(100));
        assert_eq!(after(&heart, 6, 2), None);
    }

    #[test]
    fn a_random_picture_draws_a_one_again_with_every_wider_square() {
        // Always a one: the centre is painted six times, the outermost row of the circle twice.
        let mut draws = 0;
        let stars = sparks(37_448, || {
            draws += 1;
            0
        });
        assert!(stars.iter().all(|spark| spark.after_ms == 100));
        let painted: i32 = stars
            .iter()
            .map(|spark| 6 - spark.dx.abs().max(spark.dy.abs()))
            .sum();
        assert_eq!(draws, painted);
        let mut draws = 0;
        let stars = sparks(37_448, || {
            draws += 1;
            4
        });
        assert!(stars.iter().all(|spark| spark.after_ms == 500));
        assert_eq!(draws, i32::try_from(stars.len()).unwrap_or(0));
    }
}
