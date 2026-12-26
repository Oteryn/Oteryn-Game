//! CREATURE-MOVE-1 (CREATURE-AI-0 §5.3): the shared bounded path search of the Movement owner,
//! for a player chase (RANGED-0 §8, `combat_attack::chase`) and later creatures.
//!
//! Cardinal neighbours north, east, south, west followed by diagonals; cardinal steps cost 10,
//! diagonals cost 30, plus the caller's extra tile cost (+40 over an
//! occupied tile); ties by lowest total, then lowest estimate, then neighbour order, then
//! discovery order; at most `AI01-PATH-SEARCH-WORK` (1,024) expansions and `AI01-ROUTE-STEPS`
//! (128) steps, within the caller's search distance (Chebyshev, 12 tiles for a chase). The goal
//! is the nearest tile at Chebyshev distance 1 from the target. A search state is a tile and the
//! steps taken to it, so a cheaper but longer label never hides a dearer, shorter one the step
//! bound still admits. Which tiles are path tiles and what they cost is the caller's; the search
//! never changes floors. How often a search may run is the caller's budget.
//!
//! The search is pure; its occupancy helper reads the owner census. Nothing here is durable.

pub mod current_path;
mod path_kernel;
mod path_labels;
mod path_occupancy;
mod path_tiles;
pub use path_occupancy::{PathOccupancy, standing_around};

use path_labels::SearchLabels;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::foundation::MovementLocalPosition;
use crate::movement::CardinalStep;

/// `AI01-PATH-SEARCH-WORK` (CREATURE-AI-0 §5.3, `RESOURCE_LIMITS_REGISTRY`), for a chase
/// `RANGED0-RL-04` (RANGED-0 §8): expansions per
/// search; the 1,025th expansion fails the search.
pub const PATH_SEARCH_WORK: usize = 1_024;
/// `AI01-ROUTE-STEPS` (CREATURE-AI-0 §5.3, `RESOURCE_LIMITS_REGISTRY`): steps of a route.
pub const ROUTE_STEPS: usize = 128;
/// `RANGED0-RL-05` (RANGED-0 §8, CREATURE-AI-0 §5.3): the 12-tile search distance of a chase,
/// from the start (Chebyshev).
pub const CHASE_SEARCH_DISTANCE: i32 = 12;
/// The search distance of a creature that returns to its spawn cell (Chebyshev).
pub const WALK_BACK_DISTANCE: i32 = 50;
/// The extra cost of a path tile another actor stands on (CREATURE-AI-0 §5.3 "+40 over a
/// creature"; a player is a creature of the path profile).
pub const CREATURE_COST: u32 = 40;

/// The cost of one step.
const STEP_COST: u32 = 10;
const NEIGHBOURS: [CardinalStep; 8] = [
    CardinalStep::North,
    CardinalStep::East,
    CardinalStep::South,
    CardinalStep::West,
    CardinalStep::NorthEast,
    CardinalStep::SouthEast,
    CardinalStep::SouthWest,
    CardinalStep::NorthWest,
];

/// The bounds of one search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SearchBounds {
    work: usize,
    route_steps: usize,
    distance: i32,
    directions: usize,
}

pub const fn delta(step: CardinalStep) -> (i32, i32) {
    step.delta()
}

pub fn chebyshev(from: MovementLocalPosition, to: MovementLocalPosition) -> i64 {
    let dx = (i64::from(to.x) - i64::from(from.x)).abs();
    let dy = (i64::from(to.y) - i64::from(from.y)).abs();
    dx.max(dy)
}

/// The cheapest unobstructed cardinal cost to the goal set. A diagonal costs 30, more
/// than the two cardinal steps it replaces, so this remains admissible and consistent.
fn estimate(at: MovementLocalPosition, target: MovementLocalPosition, exact: bool) -> u32 {
    let dx = (i64::from(target.x) - i64::from(at.x)).unsigned_abs();
    let dy = (i64::from(target.y) - i64::from(at.y)).unsigned_abs();
    let steps = if exact {
        dx.saturating_add(dy)
    } else if dx == 0 && dy == 0 {
        1
    } else {
        dx.saturating_sub(1).saturating_add(dy.saturating_sub(1))
    };
    u32::try_from(steps)
        .unwrap_or(u32::MAX)
        .saturating_mul(STEP_COST)
}

fn is_goal(at: MovementLocalPosition, target: MovementLocalPosition, exact: bool) -> bool {
    at.floor == target.floor
        && if exact {
            at == target
        } else {
            chebyshev(at, target) == 1
        }
}

/// The route from `start` to the nearest tile at Chebyshev distance 1 from `target` on the same
/// floor, within `distance` tiles of `start`. `tile_cost` answers each candidate tile: `None`
/// when it is no path tile, else its extra cost ([`CREATURE_COST`] over an occupied tile).
/// `Some(empty)` when `start` already is such a tile; `None` when no route is found within the
/// bounds (a failed search).
/// Tile facts must remain stable during this synchronous search; repeated visits reuse the
/// first answer. A subsequent search reads fresh facts.
pub fn route_next_to(
    start: MovementLocalPosition,
    target: MovementLocalPosition,
    distance: i32,
    tile_cost: impl FnMut(MovementLocalPosition) -> Option<u32>,
) -> Option<Vec<CardinalStep>> {
    search(
        start,
        target,
        SearchBounds {
            work: PATH_SEARCH_WORK,
            route_steps: ROUTE_STEPS,
            distance,
            directions: NEIGHBOURS.len(),
        },
        tile_cost,
    )
}

fn search(
    start: MovementLocalPosition,
    target: MovementLocalPosition,
    bounds: SearchBounds,
    tile_cost: impl FnMut(MovementLocalPosition) -> Option<u32>,
) -> Option<Vec<CardinalStep>> {
    measured_search(start, target, bounds, false, &mut 0, tile_cost)
}

/// A measured search uses the same bounded A* for chase and the exact spawn cell.
/// The field owner can add its cost to `tile_cost`; production currently supplies zero.
pub fn measured_route(
    start: MovementLocalPosition,
    target: MovementLocalPosition,
    exact: bool,
    tile_cost: impl FnMut(MovementLocalPosition) -> Option<u32>,
) -> (Option<Vec<CardinalStep>>, usize) {
    measured_route_with_distance(
        start,
        target,
        exact,
        if exact {
            WALK_BACK_DISTANCE
        } else {
            CHASE_SEARCH_DISTANCE
        },
        tile_cost,
    )
}

/// The shared measured search with an explicit caller-owned radius (TARGET-MOVE-1).
pub fn measured_route_with_distance(
    start: MovementLocalPosition,
    target: MovementLocalPosition,
    exact: bool,
    distance: i32,
    tile_cost: impl FnMut(MovementLocalPosition) -> Option<u32>,
) -> (Option<Vec<CardinalStep>>, usize) {
    let mut work = 0;
    let route = measured_search(
        start,
        target,
        SearchBounds {
            work: PATH_SEARCH_WORK,
            route_steps: ROUTE_STEPS,
            distance,
            directions: NEIGHBOURS.len(),
        },
        exact,
        &mut work,
        tile_cost,
    );
    (route, work)
}

/// Creature proposals encode only cardinal steps.
pub fn measured_creature_route(
    start: MovementLocalPosition,
    target: MovementLocalPosition,
    exact: bool,
    tile_cost: impl FnMut(MovementLocalPosition) -> Option<u32>,
) -> (Option<Vec<CardinalStep>>, usize) {
    let mut work = 0;
    let route = measured_search(
        start,
        target,
        default_search_bounds(exact, false),
        exact,
        &mut work,
        tile_cost,
    );
    (route, work)
}

fn default_search_bounds(exact: bool, diagonals: bool) -> SearchBounds {
    SearchBounds {
        work: PATH_SEARCH_WORK,
        route_steps: ROUTE_STEPS,
        distance: if exact {
            WALK_BACK_DISTANCE
        } else {
            CHASE_SEARCH_DISTANCE
        },
        directions: if diagonals { NEIGHBOURS.len() } else { 4 },
    }
}

fn measured_search(
    start: MovementLocalPosition,
    target: MovementLocalPosition,
    bounds: SearchBounds,
    exact: bool,
    expansions: &mut usize,
    mut tile_cost: impl FnMut(MovementLocalPosition) -> Option<u32>,
) -> Option<Vec<CardinalStep>> {
    use path_kernel::{SearchKernel, SearchStep};
    let mut search = SearchKernel::new(start, target, bounds, exact);
    loop {
        match search.next() {
            SearchStep::Tile(at) => search.supply(tile_cost(at)),
            SearchStep::Finished(route) => {
                *expansions = search.expansions;
                return route;
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    mod creature_path_tests;
    mod path_labels_tests;
    use super::*;

    fn at(x: i32, y: i32) -> MovementLocalPosition {
        MovementLocalPosition { x, y, floor: 7 }
    }

    fn open(_: MovementLocalPosition) -> Option<u32> {
        Some(0)
    }

    /// A chase search: the real bounds and a 12-tile search distance.
    fn chase(
        start: MovementLocalPosition,
        target: MovementLocalPosition,
        tile_cost: impl FnMut(MovementLocalPosition) -> Option<u32>,
    ) -> Option<Vec<CardinalStep>> {
        route_next_to(start, target, CHASE_SEARCH_DISTANCE, tile_cost)
    }

    /// Where `route` from `start` ends.
    fn walk(start: MovementLocalPosition, route: &[CardinalStep]) -> MovementLocalPosition {
        route.iter().fold(start, |at, step| {
            let (dx, dy) = delta(*step);
            MovementLocalPosition {
                x: at.x + dx,
                y: at.y + dy,
                floor: at.floor,
            }
        })
    }

    #[test]
    fn search_labels_price_each_direction_at_its_movement_cost() {
        for step in [
            CardinalStep::North,
            CardinalStep::East,
            CardinalStep::South,
            CardinalStep::West,
            CardinalStep::NorthEast,
            CardinalStep::SouthEast,
            CardinalStep::SouthWest,
            CardinalStep::NorthWest,
        ] {
            let start = at(0, 0);
            let (dx, dy) = delta(step);
            let mut labels = SearchLabels::new(start, 12);
            let next = labels
                .visit(at(dx, dy), 0, step, &mut |_| Some(40))
                .unwrap();
            assert_eq!(labels.get(next).cost, 40 + STEP_COST * step.pacing_cost());
        }
    }

    #[test]
    fn diagonal_corridor_routes_through_every_search_entry() {
        let corridor =
            |p: MovementLocalPosition| (p.x == p.y && (0..=3).contains(&p.x)).then_some(0);
        let exact = vec![CardinalStep::SouthEast; 3];
        let chase = vec![CardinalStep::SouthEast; 2];
        assert_eq!(
            route_next_to(at(0, 0), at(3, 3), 12, corridor),
            Some(chase.clone())
        );
        assert_eq!(
            measured_route(at(0, 0), at(3, 3), false, corridor).0,
            Some(chase)
        );
        assert_eq!(
            measured_route(at(0, 0), at(3, 3), true, corridor).0,
            Some(exact.clone())
        );
        assert_eq!(
            measured_route_with_distance(at(0, 0), at(3, 3), true, 12, corridor).0,
            Some(exact)
        );
    }

    #[test]
    fn target_move_search_uses_explicit_radius() {
        let (route, work) = measured_route_with_distance(at(0, 0), at(12, 0), true, 12, |cell| {
            assert!(chebyshev(at(0, 0), cell) <= 12);
            Some(0)
        });
        assert_eq!(route.as_ref().map(Vec::len), Some(12));
        assert!(work <= PATH_SEARCH_WORK);
        let (outside, _) = measured_route_with_distance(at(0, 0), at(13, 0), true, 12, open);
        assert!(outside.is_none());
    }

    #[test]
    fn an_open_field_route_ends_next_to_the_target_in_the_fewest_steps() {
        let route = chase(at(0, 0), at(5, 0), open).unwrap();
        assert_eq!(route, vec![CardinalStep::East; 4]);
        let diagonal = chase(at(0, 0), at(3, 3), open).unwrap();
        assert_eq!(
            diagonal.len(),
            4,
            "(2, 2) is the nearest tile next to (3, 3)"
        );
        assert_eq!(walk(at(0, 0), &diagonal), at(2, 2));
    }

    #[test]
    fn equal_routes_break_ties_by_estimate_then_neighbour_order_deterministically() {
        // Every shortest route to (2, 2) costs the same; the lower estimate and then the
        // neighbour order N, E, S, W pick one, the same one every time.
        let first = chase(at(0, 0), at(3, 3), open).unwrap();
        for _ in 0..8 {
            assert_eq!(chase(at(0, 0), at(3, 3), open).unwrap(), first);
        }
        assert_eq!(first[0], CardinalStep::East, "east precedes south");
        let north = chase(at(0, 0), at(-3, -3), open).unwrap();
        assert_eq!(north[0], CardinalStep::North, "north precedes west");
    }

    #[test]
    fn an_adjacent_or_diagonal_target_needs_no_step_and_another_floor_is_no_route() {
        assert_eq!(chase(at(0, 0), at(1, 1), open), Some(Vec::new()));
        assert_eq!(chase(at(0, 0), at(0, 1), open), Some(Vec::new()));
        let below = MovementLocalPosition {
            x: 3,
            y: 0,
            floor: 8,
        };
        assert_eq!(chase(at(0, 0), below, open), None);
    }

    #[test]
    fn a_wall_is_walked_around_and_a_closed_room_is_a_failed_search() {
        // A wall on x = 2 from y = -3 to y = 3.
        let wall = |cell: MovementLocalPosition| {
            (!(cell.x == 2 && (-3..=3).contains(&cell.y))).then_some(0)
        };
        let route = chase(at(0, 0), at(4, 0), wall).unwrap();
        let end = walk(at(0, 0), &route);
        assert_eq!(chebyshev(end, at(4, 0)), 1);
        let mut position = at(0, 0);
        for step in &route {
            position = walk(position, &[*step]);
            assert!(wall(position).is_some(), "the route never enters the wall");
        }
        // The target walled in on every side.
        let boxed = |cell: MovementLocalPosition| (chebyshev(cell, at(6, 0)) > 2).then_some(0);
        assert_eq!(chase(at(0, 0), at(6, 0), boxed), None);
    }

    #[test]
    fn a_creature_costs_forty_so_a_short_detour_goes_around_it() {
        let creature = at(1, 0);
        let cost =
            |cell: MovementLocalPosition| Some(if cell == creature { CREATURE_COST } else { 0 });
        let route = chase(at(0, 0), at(4, 0), cost).unwrap();
        let mut position = at(0, 0);
        for step in &route {
            position = walk(position, &[*step]);
            assert_ne!(position, creature, "a 2-step detour is cheaper than +40");
        }
        assert_eq!(
            route.len(),
            4,
            "around it to a diagonal neighbour of the target"
        );
    }

    #[test]
    fn a_chase_searches_twelve_tiles_from_its_start_and_routes_at_most_128_steps() {
        // The goal (12, 0) lies on the search distance; (13, 0) lies beyond it.
        assert_eq!(chase(at(0, 0), at(13, 0), open).map(|r| r.len()), Some(12));
        assert_eq!(chase(at(0, 0), at(14, 0), open), None);
        assert_eq!(ROUTE_STEPS, 128);
        assert_eq!(PATH_SEARCH_WORK, 1_024);
        // Within a wide distance a route holds at most `ROUTE_STEPS` steps.
        let wide = |target| route_next_to(at(0, 0), target, i32::MAX, open).map(|r| r.len());
        assert_eq!(wide(at(129, 0)), Some(128));
        assert_eq!(wide(at(130, 0)), None);
    }

    #[test]
    fn a_dearer_shorter_label_survives_a_cheaper_longer_one_under_the_step_bound() {
        // Through the creature on (1, 0): 4 steps costing 80; around it: 6 steps costing 70,
        // beyond a 4-step bound. Only (4, 0) is an admitted goal. The off-axis surcharge
        // keeps a four-step diagonal shortcut dearer than the direct route.
        let creature = at(1, 0);
        let cost = |cell: MovementLocalPosition| {
            if cell.x >= 4 && cell.y != 0 {
                return None;
            }
            Some(if cell == creature {
                CREATURE_COST
            } else if cell.x == 1 && cell.y != 0 {
                10
            } else {
                0
            })
        };
        let cheap = chase(at(0, 0), at(5, 0), cost).unwrap();
        assert_eq!(cheap.len(), 6);
        let mut position = at(0, 0);
        let mut total = 0;
        for step in cheap {
            position = walk(position, &[step]);
            total += STEP_COST * step.pacing_cost() + cost(position).unwrap();
        }
        assert_eq!(total, 70);
        let bounds = SearchBounds {
            work: PATH_SEARCH_WORK,
            route_steps: 4,
            distance: i32::MAX,
            directions: NEIGHBOURS.len(),
        };
        let route = search(at(0, 0), at(5, 0), bounds, cost).unwrap();
        assert_eq!(route, vec![CardinalStep::East; 4]);
        assert_eq!(walk(at(0, 0), &route[..1]), creature);
    }

    #[test]
    fn the_1025th_expansion_fails_the_search() {
        // A corridor open only on y = 0: reaching (n, 0) expands (0, 0) .. (n - 1, 0) and
        // pops (n, 0) as the goal without expanding it.
        let corridor = |cell: MovementLocalPosition| (cell.y == 0).then_some(0);
        let bounds = SearchBounds {
            work: PATH_SEARCH_WORK,
            route_steps: usize::MAX,
            distance: i32::MAX,
            directions: NEIGHBOURS.len(),
        };
        let route = search(at(0, 0), at(1_025, 0), bounds, corridor).map(|r| r.len());
        assert_eq!(route, Some(1_024), "1,024 expansions reach (1024, 0)");
        assert_eq!(search(at(0, 0), at(1_026, 0), bounds, corridor), None);
    }

    #[test]
    fn a_corridor_route_needing_the_full_work_bound_is_found_and_one_more_fails() {
        // `RANGED0-RL-04` / `AI01-PATH-SEARCH-WORK`: in a one-tile corridor every tile before
        // the goal is expanded once, so a target `k` tiles away costs `k - 1` expansions.
        let corridor = |cell: MovementLocalPosition| (cell.y == 0).then_some(0);
        let unbounded = |work| SearchBounds {
            work,
            route_steps: usize::MAX,
            distance: i32::MAX,
            directions: NEIGHBOURS.len(),
        };
        let far = |expansions: usize| at(i32::try_from(expansions + 1).unwrap(), 0);
        let route = search(
            at(0, 0),
            far(PATH_SEARCH_WORK),
            unbounded(PATH_SEARCH_WORK),
            corridor,
        );
        assert_eq!(route.map(|steps| steps.len()), Some(PATH_SEARCH_WORK));
        assert_eq!(
            search(
                at(0, 0),
                far(PATH_SEARCH_WORK + 1),
                unbounded(PATH_SEARCH_WORK),
                corridor,
            ),
            None,
            "the 1,025th expansion fails the search"
        );
    }

    #[test]
    fn an_unreachable_goal_fails_within_the_work_bound() {
        let mut calls = 0_usize;
        let unreachable = |cell: MovementLocalPosition| {
            calls += 1;
            (chebyshev(cell, at(12, 0)) > 1).then_some(0)
        };
        assert_eq!(chase(at(0, 0), at(12, 0), unreachable), None);
        assert!(calls <= 4 * PATH_SEARCH_WORK, "{calls} tile reads");
    }
}
