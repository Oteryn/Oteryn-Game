//! Same-floor Chebyshev reach in the native coordinate frame.

/// Whether the two positions share a floor and differ by at most one tile per axis.
pub fn within_reach(actor: (i32, i32, i32), target: (i32, i32, i32)) -> bool {
    actor.2 == target.2
        && (i64::from(actor.0) - i64::from(target.0)).abs() <= 1
        && (i64::from(actor.1) - i64::from(target.1)).abs() <= 1
}

/// How far a player throws an item it can carry, per axis (Crystal 201189f8 item.hpp:331).
pub const THROW_RANGE: u32 = 15;
/// The same for a movable item that nobody can carry.
pub const HEAVY_THROW_RANGE: u32 = 2;
/// The tiles around an item that it can be thrown to, per axis: the client's view
/// (Crystal 201189f8 map_const.hpp:20, the defaults of `Map::canThrowObjectTo`).
const THROW_VIEW: (u32, u32) = (8, 6);

/// Whether a throw onto `target` ends within `range` of the player, on the player's floor.
pub fn within_throw(player: (i32, i32, i32), target: (i32, i32, i32), range: u32) -> bool {
    player.2 == target.2
        && player.0.abs_diff(target.0) <= range
        && player.1.abs_diff(target.1) <= range
}

/// What a throw needs to know of one tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ThrowTile {
    pub ground: bool,
    pub blocks_projectile: bool,
}

/// Whether an item on `from` can be thrown onto `to` of the same floor: Crystal 201189f8
/// map.cpp `canThrowObjectTo` and `isSightClear`. Floors count upwards to 0, the topmost one.
pub fn throw_clear(
    from: (i32, i32, i32),
    to: (i32, i32, i32),
    tile: impl Fn((i32, i32, i32)) -> ThrowTile,
) -> bool {
    if from.2 != to.2
        || from.0.abs_diff(to.0) > THROW_VIEW.0
        || from.1.abs_diff(to.1) > THROW_VIEW.1
    {
        return false;
    }
    if within_reach(from, to) || from.2 == 0 {
        return true;
    }
    let open = |at| !tile(at).blocks_projectile;
    // Corner cases around solid tiles can be asymmetric, so the reverse ray counts too.
    if sight_line(from, to, open) || sight_line(to, from, open) {
        return true;
    }
    // Above the obstacle, where the floor above leaves both ends and the way open.
    let above = |at: (i32, i32, i32)| (at.0, at.1, at.2 + 1);
    let uncovered = |at| {
        let tile = tile(at);
        !tile.ground && !tile.blocks_projectile
    };
    uncovered(above(from)) && sight_line(above(from), above(to), open) && uncovered(above(to))
}

/// Crystal's `Map::checkSightLine`: every tile between the two ends is open.
fn sight_line(
    from: (i32, i32, i32),
    to: (i32, i32, i32),
    open: impl Fn((i32, i32, i32)) -> bool,
) -> bool {
    // Relative to `to`, so the line passes through the origin.
    let (dx, dy) = (
        i64::from(to.0) - i64::from(from.0),
        i64::from(to.1) - i64::from(from.1),
    );
    let (step_x, step_y) = (dx.signum(), dy.signum());
    let off = |x: i64, y: i64| (dy * x - dx * y).abs();
    let (mut x, mut y) = (-dx, -dy);
    while (x, y) != (0, 0) {
        let horizontal = off(x + step_x, y);
        let vertical = off(x, y + step_y);
        let diagonal = off(x + step_x, y + step_y);
        if y != 0 && (x == 0 || horizontal > vertical || horizontal > diagonal) {
            y += step_y;
        }
        if x != 0 && (y == 0 || vertical > horizontal || vertical > diagonal) {
            x += step_x;
        }
        if (x, y) == (0, 0) {
            break;
        }
        let at = (
            i32::try_from(i64::from(to.0) + x),
            i32::try_from(i64::from(to.1) + y),
        );
        if !matches!(at, (Ok(x), Ok(y)) if open((x, y, from.2))) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reach_is_one_tile_on_the_actors_floor() {
        assert!(within_reach((10, 10, -7), (11, 9, -7)));
        assert!(within_reach((10, 10, -7), (10, 10, -7)));
        assert!(!within_reach((10, 10, -7), (12, 10, -7)));
        assert!(!within_reach((10, 10, -7), (10, 10, -6)));
        assert!(!within_reach((i32::MIN, 0, 7), (i32::MAX, 0, 7)));
    }

    #[test]
    fn a_throw_lands_up_to_fifteen_tiles_from_the_player_on_its_floor() {
        assert!(within_throw((100, 100, -7), (115, 85, -7), THROW_RANGE));
        assert!(!within_throw((100, 100, -7), (116, 100, -7), THROW_RANGE));
        assert!(!within_throw((100, 100, -7), (100, 84, -7), THROW_RANGE));
        assert!(!within_throw((100, 100, -7), (101, 100, -6), THROW_RANGE));
        assert!(!within_throw(
            (100, 100, -7),
            (103, 100, -7),
            HEAVY_THROW_RANGE
        ));
    }

    #[test]
    fn a_thrown_item_stays_in_the_view_around_its_own_tile() {
        let open = |_| ThrowTile::default();
        let from = (100, 100, -7);
        assert!(throw_clear(from, (108, 94, -7), open));
        assert!(!throw_clear(from, (109, 100, -7), open));
        assert!(!throw_clear(from, (100, 107, -7), open));
        assert!(!throw_clear(from, (101, 100, -8), open));
    }

    #[test]
    fn a_wall_stops_a_throw_unless_the_floor_above_is_open() {
        let from = (100, 100, -7);
        let to = (104, 100, -7);
        let wall = |at: (i32, i32, i32)| ThrowTile {
            ground: false,
            blocks_projectile: at == (102, 100, -7),
        };
        // Under the open sky the item flies over the wall.
        assert!(throw_clear(from, to, wall));
        // A roof over either end, or a second wall storey, stops it.
        for closed in [(100, 100, -6), (104, 100, -6)] {
            assert!(!throw_clear(from, to, |at| ThrowTile {
                ground: at == closed,
                ..wall(at)
            }));
        }
        assert!(!throw_clear(from, to, |at| ThrowTile {
            ground: false,
            blocks_projectile: (at.0, at.1) == (102, 100),
        }));
        // Neither end tile nor a neighbour's own wall counts.
        let solid = |_| ThrowTile {
            ground: true,
            blocks_projectile: true,
        };
        assert!(throw_clear(from, (101, 101, -7), solid));
        assert!(!throw_clear(from, (102, 100, -7), solid));
        // No floor lies above the topmost one.
        assert!(throw_clear((100, 100, 0), (104, 100, 0), solid));
    }

    #[test]
    fn a_ray_open_in_one_direction_is_enough() {
        // The two rays between these ends pass different middle tiles.
        let (from, to) = ((0, 0, -8), (2, 1, -8));
        let passed = |from, to| {
            let seen = std::cell::RefCell::new(Vec::new());
            sight_line(from, to, |at| {
                seen.borrow_mut().push(at);
                true
            });
            seen.into_inner()
        };
        let (forward, reverse) = (passed(from, to), passed(to, from));
        assert_ne!(forward, reverse);
        let blocked = |walls: Vec<(i32, i32, i32)>| {
            !throw_clear(from, to, |at| ThrowTile {
                ground: at.2 != from.2,
                blocks_projectile: walls.contains(&at),
            })
        };
        assert!(!blocked(forward.clone()));
        assert!(!blocked(reverse.clone()));
        assert!(blocked([forward, reverse].concat()));
    }
}
