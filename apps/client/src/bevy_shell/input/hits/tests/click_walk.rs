//! A long click walk that meets obstacles: from the raw click to every request for the route.
use super::{
    gestures::{Checked, position, press, release, sent},
    *,
};
use oteryn_session::{AppliedDelta, SessionEvent, WorldSpatialObservation};

/// Six tiles east of the player, at the edge of the view.
const GOAL: (i32, i32) = (106, 100);

fn walking(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    _: &mut PlayView,
) -> TestResult {
    outbox.bevy_target_walk_selected();
    Ok(())
}
fn route_request() -> Vec<PlayCommand> {
    vec![PlayCommand::TargetWalk(position(GOAL.0, GOAL.1))]
}

/// The server's side of the walk.
struct Server {
    sequence: u64,
}
impl Server {
    fn next(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }
    fn accepts(&self, f: &Fixture) {
        f.outbox.bevy_target_walk_accepted();
    }
    fn walks_to(&mut self, f: &Fixture, x: i32) {
        let sequence = self.next();
        f.outbox.push(vec![SessionEvent::WorldSpatial(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence,
            new_revision: sequence + 1,
            value: WorldSpatialObservation {
                content_generation: [0; 32],
                actor_position: position(x, GOAL.1),
            },
        })]);
    }
    /// The next step of the accepted walk is refused.
    fn finds_no_way(&mut self, f: &Fixture) {
        f.outbox.bevy_target_walk_no_way(self.next());
    }
}

/// The accepted click walk to `GOAL`.
fn clicked() -> Checked<(Fixture, Server)> {
    let mut f = fixture_with(1., false, false, walking)?;
    let server = Server { sequence: 0 };
    click(&mut f)?;
    server.accepts(&f);
    let more = sent(&mut f)?;
    assert!(more.is_empty(), "{more:?}");
    Ok((f, server))
}
fn click(f: &mut Fixture) -> TestResult {
    press(f, GOAL, MouseButton::Left)?;
    release(f, GOAL, MouseButton::Left)?;
    assert_eq!(sent(f)?, route_request());
    Ok(())
}

#[test]
fn a_click_walk_asks_for_a_new_route_when_its_third_step_is_refused() -> TestResult {
    let (mut f, mut server) = clicked()?;
    for x in [101, 102] {
        server.walks_to(&f, x);
        assert!(sent(&mut f)?.is_empty(), "the walk is on its way");
    }
    server.finds_no_way(&f);
    assert_eq!(sent(&mut f)?, route_request());
    server.accepts(&f);
    for x in 103..=GOAL.0 {
        server.walks_to(&f, x);
        assert!(sent(&mut f)?.is_empty(), "the walk is on its way");
    }
    // The walk is over: a later refusal is not about it.
    server.finds_no_way(&f);
    assert!(sent(&mut f)?.is_empty(), "the finished walk started again");
    Ok(())
}

#[test]
fn a_click_walk_against_a_closed_way_gives_up_and_a_new_click_walks_again() -> TestResult {
    let (mut f, mut server) = clicked()?;
    let mut requests = 0;
    for _ in 0..12 {
        server.finds_no_way(&f);
        let commands = sent(&mut f)?;
        if commands.is_empty() {
            break;
        }
        assert_eq!(commands, route_request());
        requests += 1;
        server.accepts(&f);
    }
    // `localplayer.cpp:129` tries three to four times.
    assert!((1..=4).contains(&requests), "{requests} new requests");
    for _ in 0..3 {
        server.finds_no_way(&f);
        assert!(sent(&mut f)?.is_empty(), "the walk gave up already");
    }
    click(&mut f)
}

/// Every step starts the count of tries again (`localplayer.cpp:67`): a walk past several
/// obstacles does not stop while it makes progress.
#[test]
fn a_click_walk_past_many_obstacles_keeps_going_while_it_advances() -> TestResult {
    let (mut f, mut server) = clicked()?;
    for x in 101..GOAL.0 {
        server.walks_to(&f, x);
        assert!(sent(&mut f)?.is_empty(), "the walk is on its way");
        server.finds_no_way(&f);
        assert_eq!(sent(&mut f)?, route_request(), "blocked at {x},100");
        server.accepts(&f);
    }
    Ok(())
}
