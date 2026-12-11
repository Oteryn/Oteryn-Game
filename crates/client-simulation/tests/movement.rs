use oteryn_client_domain::{
    TileCoord,
    movement::{StepDir, StepResult},
};
use oteryn_client_simulation::movement::{
    ClickWalk, DEFAULT_GROUND_SPEED, SPEED_MIN, StepSpeedTable,
};
use std::time::Duration;

#[test]
fn embedded_step_speeds_round_up_to_a_server_beat() -> Result<(), &'static str> {
    let table = StepSpeedTable::embedded().ok_or("embedded step speed table is missing")?;

    // The checked-in server canary samples speed 110 at 278 and speed 220 at 500.
    assert_eq!(
        table.step_duration(110, DEFAULT_GROUND_SPEED),
        Some(Duration::from_millis(550))
    );
    assert_eq!(
        table.step_duration(220, DEFAULT_GROUND_SPEED),
        Some(Duration::from_millis(300))
    );
    assert_eq!(
        table.step_duration(SPEED_MIN - 1, DEFAULT_GROUND_SPEED),
        None
    );
    assert_eq!(table.step_duration(110, 0), None);
    Ok(())
}

#[test]
fn a_paced_walk_waits_for_acknowledgement_and_pacing_then_stops_on_refusal() {
    let origin = TileCoord::new(0, 0);
    let goal = TileCoord::new(2, -2);
    let ms = Duration::from_millis;
    let mut walk = ClickWalk::new();

    assert_eq!(walk.goal(), None);
    assert_eq!(walk.next_paced_step(origin, ms(0)), None);
    walk.set_goal(goal);
    assert_eq!(walk.goal(), Some(goal));

    // Equal horizontal and vertical distances select the horizontal step.
    assert_eq!(walk.next_paced_step(origin, ms(0)), Some(StepDir::East));
    assert_eq!(walk.next_paced_step(origin, ms(20)), None);
    walk.on_paced_result(StepResult::Moved, ms(20), ms(550));

    let after_first_step = StepDir::East.from(origin);
    assert_eq!(walk.next_paced_step(after_first_step, ms(569)), None);
    assert_eq!(
        walk.next_paced_step(after_first_step, ms(570)),
        Some(StepDir::North)
    );
    walk.on_paced_result(StepResult::Refused, ms(590), ms(550));
    assert_eq!(walk.goal(), None);
    assert_eq!(walk.next_paced_step(after_first_step, ms(2_000)), None);
}

#[test]
fn cancelling_an_in_flight_walk_prevents_a_follow_up_after_the_acknowledgement() {
    let origin = TileCoord::new(0, 0);
    let mut walk = ClickWalk::new();
    walk.set_goal(TileCoord::new(3, 0));
    assert_eq!(walk.next_step(origin), Some(StepDir::East));

    walk.cancel();
    walk.on_result(StepResult::Moved);

    assert_eq!(walk.next_step(StepDir::East.from(origin)), None);
}
