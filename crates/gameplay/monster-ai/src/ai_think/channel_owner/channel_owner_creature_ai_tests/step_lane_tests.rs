//! The step lane keeps the rules of the generic owner timer lane it stands for.
use super::*;
use crate::ai_think::creature_steps::StepLane;
use crate::ai_think::creature_steps::step_lane::DueStep;

fn lane(channel: &Channel) -> StepLane {
    let binding = channel.runtime.binding();
    StepLane::new(binding.runtime_scope(), binding.scope_generation())
}

fn schedule(channel: &mut Channel, lane: &mut StepLane, actor: ExactActorRef, due: u64) -> bool {
    let stamp = channel.runtime.issue_owner_work().expect("stamp");
    let fence = channel.runtime.owner_fence().expect("fence");
    lane.schedule(fence, stamp, actor, due)
}

fn fire_all(channel: &Channel, lane: &mut StepLane, through: u64) -> Vec<ExactActorRef> {
    let fence = channel.runtime.owner_fence().expect("fence");
    std::iter::from_fn(|| {
        lane.take_due(
            fence,
            through,
            |actor| channel.runtime.contains_live_creature(actor),
            |_| DueStep::Fire,
        )
    })
    .collect()
}

#[test]
fn steps_fire_by_deadline_then_by_the_order_they_were_given() {
    let mut channel = Channel::new();
    let actors = (0..4)
        .map(|index| channel.admit(at(110 + index, 100), 0))
        .collect::<Vec<_>>();
    let mut lane = lane(&channel);
    for (actor, due) in [(2, 9), (0, 9), (3, 4), (1, 30)] {
        assert!(schedule(&mut channel, &mut lane, actors[actor], due));
    }
    assert!(!schedule(&mut channel, &mut lane, actors[1], 1));
    assert_eq!(
        fire_all(&channel, &mut lane, 9),
        [actors[3], actors[2], actors[0]]
    );
    assert_eq!(lane.pending_len(), 1);
    lane.cancel(actors[1]);
    assert!(fire_all(&channel, &mut lane, u64::MAX).is_empty());
    assert!(schedule(&mut channel, &mut lane, actors[1], 2));
}

#[test]
fn a_skipped_step_stays_and_a_held_one_stops_the_turn() {
    let mut channel = Channel::new();
    let actors = (0..3)
        .map(|index| channel.admit(at(110 + index, 100), 0))
        .collect::<Vec<_>>();
    let mut lane = lane(&channel);
    for (actor, due) in actors.iter().zip([1, 2, 3]) {
        assert!(schedule(&mut channel, &mut lane, *actor, due));
    }
    let fence = channel.runtime.owner_fence().expect("fence");
    let fired = lane.take_due(
        fence,
        3,
        |_| true,
        |actor| {
            if actor == actors[0] {
                DueStep::Skip
            } else {
                DueStep::Fire
            }
        },
    );
    assert_eq!(fired, Some(actors[1]));
    assert_eq!(lane.take_due(fence, 3, |_| true, |_| DueStep::Hold), None);
    assert_eq!(lane.pending_len(), 2);
}

/// A dead creature's timer never fires and does not keep the next creature of its slot from
/// having one.
#[test]
fn a_dead_creature_leaves_its_timer_to_nobody() {
    let mut channel = Channel::new();
    let dead = channel.admit(at(110, 100), 0);
    let mut lane = lane(&channel);
    assert!(schedule(&mut channel, &mut lane, dead, 5));
    assert!(channel.runtime.kill_creature_for_test(dead));
    channel.runtime.remove_test_actor(dead).expect("despawn");
    let next = channel.admit(at(110, 100), 0);
    assert_eq!(next.actor_local_id(), dead.actor_local_id());
    assert!(schedule(&mut channel, &mut lane, next, 8));
    assert_eq!(lane.pending_len(), 1);
    assert_eq!(fire_all(&channel, &mut lane, 8), [next]);

    assert!(schedule(&mut channel, &mut lane, next, 9));
    assert!(channel.runtime.kill_creature_for_test(next));
    assert!(fire_all(&channel, &mut lane, 9).is_empty());
    assert_eq!(lane.pending_len(), 0);
}
