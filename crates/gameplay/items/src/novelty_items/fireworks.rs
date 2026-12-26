//! The special fireworks of Crystal 201189f8
//! data-global/scripts/actions/other/special_firework_rocket.lua:1-191.
//!
//! The receipt takes the rocket from its tile. What follows is only a show: the burning rocket
//! lies there for ten seconds, then its picture appears tile by tile.

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/items/burning-rocket.json"),
    burning_rocket: u16,
    burn_ms: u32,
    in_a_container: Key,
);

#[test]
fn loads_burning_rocket() -> Result<(), serde_json::Error> {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/items/burning-rocket.json"
    ))?;
    assert_eq!(
        json,
        serde_json::json!({
            "burning_rocket": PROFILE.burning_rocket,
            "burn_ms": PROFILE.burn_ms,
            "in_a_container": PROFILE.in_a_container,
        })
    );
    Ok(())
}

/// special_firework_rocket.lua:2: the rocket while it burns.
pub const BURNING_ROCKET: u16 = PROFILE.burning_rocket;
pub const BURN_MS: u32 = PROFILE.burn_ms;
pub const IN_A_CONTAINER: &str = PROFILE.in_a_container;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Fireworks<'a> {
    #[serde(borrow)]
    pictures: std::collections::BTreeMap<&'a str, Vec<&'a str>>,
    #[serde(borrow)]
    rockets: [(u32, &'a str, u16, Order); 11],
    random_steps: u8,
    step_ms: u32,
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static FIREWORKS: std::sync::LazyLock<Fireworks<'static>> = std::sync::LazyLock::new(|| {
    let data: Fireworks =
        serde_json::from_str(include_str!("../../../../../content/items/fireworks.json"))
            .expect("invalid fireworks content");
    assert!(
        data.random_steps > 0
            && data.step_ms > 0
            && data
                .rockets
                .iter()
                .all(|row| data.pictures.contains_key(row.1))
            && data.pictures.values().all(|picture| !picture.is_empty()
                && picture.iter().all(|line| !line.is_empty()
                    && line.len() == picture[0].len()
                    && line.bytes().all(|b| matches!(b, b'0' | b'1'))))
    );
    data
});

#[test]
fn loads_fireworks() {
    std::sync::LazyLock::force(&FIREWORKS);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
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

/// special_firework_rocket.lua:5-111 and register_spells.lua:263-366.
static ROCKETS: std::sync::LazyLock<[SpecialFirework; 11]> = std::sync::LazyLock::new(|| {
    FIREWORKS
        .rockets
        .map(|(id, area, effect, order)| SpecialFirework {
            id,
            area: &FIREWORKS.pictures[area],
            effect,
            order,
        })
});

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
                                value = 1 + draw() % FIREWORKS.random_steps;
                            }
                        }
                        u32::from(value)
                    }
                };
                sparks.push(Spark {
                    dx,
                    dy,
                    after_ms: steps * FIREWORKS.step_ms,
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
