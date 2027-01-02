#![allow(clippy::expect_used)]
use super::*;

#[test]
fn near_counter_saturates_decays_and_never_doubles_flee() {
    let actor = crate::ai_think::think_tests::movement_fixtures::actor();
    let at = MovementLocalPosition {
        x: 0,
        y: 0,
        floor: 7,
    };
    let mut near = NearCounter::default();
    let close = MovementGoal::Chase { actor, at };
    let far = MovementGoal::KeepDistance {
        actor,
        at: MovementLocalPosition { x: 9, ..at },
        distance: 4,
    };
    assert!(near.evaluate(at, close));
    assert!(near.evaluate(at, close));
    assert!(near.evaluate(at, close));
    assert!(near.evaluate(at, far));
    assert!(!near.evaluate(at, far));
    assert!(!near.evaluate(at, MovementGoal::Flee { actor, at }));
}

#[test]
fn dance_extremes_keep_adjacency_and_flee_stops_at_eleven() {
    let actor = crate::ai_think::think_tests::movement_fixtures::actor();
    let at = MovementLocalPosition {
        x: 0,
        y: 0,
        floor: 7,
    };
    let goal = MovementGoal::Chase {
        actor,
        at: MovementLocalPosition { x: 1, ..at },
    };
    assert_eq!(goal.local_step(at, 1_000_000, 999_999, |_| true), None);
    let step = goal.local_step(at, 0, 0, |_| true).expect("dance");
    assert_eq!(
        chebyshev(
            destination(at, step).expect("step"),
            goal.target().expect("target").1
        ),
        1
    );
    let goal = MovementGoal::Flee {
        actor,
        at: MovementLocalPosition { x: 11, ..at },
    };
    assert_eq!(goal.local_step(at, 0, 0, |_| true), None);
}

#[test]
fn keep_distance_four_flee_corner_and_wander_radius_are_local_goal_rules() {
    let actor = crate::ai_think::think_tests::movement_fixtures::actor();
    let origin = MovementLocalPosition {
        x: 0,
        y: 0,
        floor: 7,
    };
    let target = MovementLocalPosition { x: 8, ..origin };
    let goal = MovementGoal::KeepDistance {
        actor,
        at: target,
        distance: 4,
    };
    let mut at = origin;
    for _ in 0..8 {
        if let Some(step) = goal.local_step(at, 0, 0, |_| true) {
            at = destination(at, step).expect("step");
        }
    }
    assert_eq!(chebyshev(at, target), 4);
    let flee = MovementGoal::Flee {
        actor,
        at: MovementLocalPosition { x: 2, ..origin },
    };
    assert_eq!(
        flee.local_step(origin, 0, 0, |_| true),
        Some(CardinalStep::West)
    );
    let step = flee
        .local_step(origin, 0, 0, |next| next.x == 0)
        .expect("cornered side step");
    assert_eq!(
        chebyshev(
            destination(origin, step).expect("side step"),
            flee.target().expect("target").1
        ),
        2
    );
    at = origin;
    let wander = MovementGoal::Wander {
        anchor: origin,
        radius: 1,
        interval_ms: 2000,
    };
    for draw in 0..64 {
        if let Some(step) = wander.local_step(at, 0, draw, |_| true) {
            at = destination(at, step).expect("wander");
        }
        assert!(chebyshev(at, origin) <= 1);
    }
}

#[test]
fn ranged_dance_keeps_the_distance_the_side_and_the_sight() {
    let actor = crate::ai_think::think_tests::movement_fixtures::actor();
    let target = MovementLocalPosition {
        x: 0,
        y: 0,
        floor: 7,
    };
    let at = MovementLocalPosition {
        x: 3,
        y: 2,
        ..target
    };
    let goal = MovementGoal::KeepDistance {
        actor,
        at: target,
        distance: 3,
    };
    // South keeps the distance too, but moves further to the far side.
    for draw in [0, 1_000_000, 2_000_000, 3_000_000] {
        assert_eq!(
            goal.dance_step(at, 0, draw, |_| true, |_| true),
            Some(CardinalStep::North)
        );
    }
    assert_eq!(
        goal.dance_step(at, 1_000_000, 999_999, |_| true, |_| true),
        None
    );
    assert_eq!(goal.dance_step(at, 0, 0, |from| from == at, |_| true), None);
    assert_eq!(goal.dance_step(at, 0, 0, |_| true, |_| false), None);
    assert_eq!(goal.dance_step(target, 0, 0, |_| true, |_| true), None);
}

fn cell(x: i32, y: i32) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor: 7 }
}

fn drawn(
    goal: MovementGoal,
    at: MovementLocalPosition,
    admits: impl Fn(MovementLocalPosition) -> bool,
) -> std::collections::BTreeMap<String, usize> {
    let mut seen = std::collections::BTreeMap::new();
    for draw in 0..12_u64 {
        let step = goal.local_step(at, 0, draw * 1_000_000 + draw, &admits);
        *seen.entry(format!("{step:?}")).or_default() += 1;
    }
    seen
}

fn even<const N: usize>(steps: [CardinalStep; N]) -> std::collections::BTreeMap<String, usize> {
    steps
        .into_iter()
        .map(|step| (format!("{:?}", Some(step)), 12 / N))
        .collect()
}

#[test]
fn a_random_step_and_a_dance_draw_evenly_among_the_open_directions() {
    let actor = crate::ai_think::think_tests::movement_fixtures::actor();
    let wander = MovementGoal::Wander {
        anchor: cell(0, 0),
        radius: 5,
        interval_ms: 1_000,
    };
    assert_eq!(
        drawn(wander, cell(0, 0), |next| next == cell(1, 0)),
        even([CardinalStep::East])
    );
    assert_eq!(
        drawn(wander, cell(0, 0), |next| next != cell(1, 0)),
        even([CardinalStep::North, CardinalStep::South, CardinalStep::West])
    );
    // North of its target only east and west keep adjacency.
    let chase = MovementGoal::Chase {
        actor,
        at: cell(0, 1),
    };
    assert_eq!(
        drawn(chase, cell(0, 0), |_| true),
        even([CardinalStep::East, CardinalStep::West])
    );
}

#[test]
fn a_ranged_creature_backs_away_by_an_even_draw_and_round_obstacles() {
    let actor = crate::ai_think::think_tests::movement_fixtures::actor();
    let keep = |x, y| MovementGoal::KeepDistance {
        actor,
        at: cell(x, y),
        distance: 4,
    };
    // On one tile with its target: any open step.
    assert_eq!(
        drawn(keep(0, 0), cell(0, 0), |next| next != cell(0, -1)),
        even([CardinalStep::East, CardinalStep::South, CardinalStep::West])
    );
    // A diagonal target: either outward step, else the diagonal between them.
    assert_eq!(
        drawn(keep(-1, -1), cell(0, 0), |_| true),
        even([CardinalStep::South, CardinalStep::East])
    );
    assert_eq!(
        drawn(keep(-1, -1), cell(0, 0), |next| next == cell(1, 1)
            || next == cell(0, -1)),
        even([CardinalStep::SouthEast])
    );
    // A straight target: out, else to a side, else diagonally out, and never nearer.
    assert_eq!(
        drawn(keep(0, -2), cell(0, 0), |_| true),
        even([CardinalStep::South])
    );
    assert_eq!(
        drawn(keep(0, -2), cell(0, 0), |next| next.y <= 0),
        even([CardinalStep::West, CardinalStep::East])
    );
    assert_eq!(
        drawn(keep(0, -2), cell(0, 0), |next| next == cell(1, 1)),
        even([CardinalStep::SouthEast])
    );
    assert_eq!(
        keep(0, -2).local_step(cell(0, 0), 0, 0, |next| next == cell(0, -1)),
        None
    );
}

#[test]
fn flight_takes_the_diagonal_when_the_outward_steps_are_blocked() {
    let actor = crate::ai_think::think_tests::movement_fixtures::actor();
    let flee = |x, y| MovementGoal::Flee {
        actor,
        at: cell(x, y),
    };
    assert_eq!(
        flee(-1, -1).local_step(cell(0, 0), 0, 0, |next| next != cell(1, 0)
            && next != cell(0, 1)),
        Some(CardinalStep::SouthEast)
    );
    assert_eq!(
        flee(0, -1).local_step(cell(0, 0), 0, 0, |next| next == cell(-1, 1)),
        Some(CardinalStep::SouthWest)
    );
}
