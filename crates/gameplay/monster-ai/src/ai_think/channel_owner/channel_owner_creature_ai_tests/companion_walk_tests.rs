//! A creature of a player walks by its owner's orders through the Channel's real step timer.
use super::*;
use crate::ai_think::companion::CompanionOrder;
use crate::movement::path_search::chebyshev;

/// A creature of the Channel's player at `position`, known to the table as nothing else.
fn companion(channel: &mut Channel, position: MovementLocalPosition) -> ExactActorRef {
    let creature = channel.admit(position, 0);
    let state = channel
        .table
        .state(creature)
        .map(|state| CreatureAiState::new(creature, state.profile().clone(), position))
        .expect("wild entry");
    channel.table.admit_companion_state(state, 0);
    creature
}

fn order(channel: &mut Channel, creature: ExactActorRef, attack: Option<ExactActorRef>) {
    let follow = Some(channel.player);
    channel.table.order_companion(
        creature,
        CompanionOrder {
            attack,
            follow,
            exposed: true,
            protection: None,
        },
    );
}

fn distance(channel: &Channel, one: ExactActorRef, other: ExactActorRef) -> i64 {
    chebyshev(channel.position(one), channel.position(other))
}

#[test]
fn a_companion_follows_its_master_and_stops_two_tiles_away() {
    let mut channel = Channel::new();
    let creature = companion(&mut channel, at(106, 100));
    channel.advance_movement(2 * SECOND, true);
    assert_eq!(
        channel.position(creature),
        at(106, 100),
        "no order, no step"
    );

    order(&mut channel, creature, None);
    channel.advance_movement(40 * SECOND, true);
    assert_eq!(distance(&channel, creature, channel.player), 2);

    // The master walks on; the standing companion comes after it without a new order.
    let mut now = 40 * SECOND;
    for step in 1..=4 {
        let _ = channel.walk(at(115 + step, 100), now);
        now += SECOND;
        channel.advance_movement(now, true);
    }
    channel.advance_movement(now + 20 * SECOND, true);
    assert_eq!(distance(&channel, creature, channel.player), 2);
}

#[test]
fn a_companion_leaves_its_master_for_the_ordered_target_only() {
    let mut channel = Channel::new();
    let creature = companion(&mut channel, at(113, 100));
    let near = channel.admit(at(112, 101), 0);
    let target = channel.admit(at(113, 107), 0);
    order(&mut channel, creature, None);
    let think = |channel: &mut Channel, now| {
        channel
            .table
            .think_companions(&channel.runtime, now, &channel.root, &channel.revisions)
    };
    assert!(
        think(&mut channel, 0).is_empty(),
        "without an order it attacks nobody, the adjacent creature included"
    );

    // Only the companion moves here: the wild creatures have not thought.
    order(&mut channel, creature, Some(target));
    assert_eq!(think(&mut channel, SECOND), [(creature, target)]);
    channel.advance_movement(20 * SECOND, true);
    assert_eq!(channel.position(target), at(113, 107));
    assert_eq!(channel.position(near), at(112, 101));
    assert_eq!(distance(&channel, creature, target), 1);

    order(&mut channel, creature, None);
    channel.advance_movement(40 * SECOND, true);
    assert_eq!(distance(&channel, creature, channel.player), 2);
}

#[test]
fn a_companion_attacks_the_player_its_order_names() {
    let mut channel = Channel::new();
    let creature = companion(&mut channel, at(113, 100));
    let player = channel.player;
    order(&mut channel, creature, Some(player));
    let attacking =
        channel
            .table
            .think_companions(&channel.runtime, SECOND, &channel.root, &channel.revisions);
    assert_eq!(attacking, [(creature, player)]);
}

#[test]
fn a_companion_has_no_wild_think_and_no_player_wakes_it() {
    let mut channel = Channel::new();
    let creature = companion(&mut channel, at(110, 100));
    assert_eq!(channel.table.due(creature), None);
    assert!(channel.walk(at(114, 100), SECOND).is_empty());
    assert!(channel.thinks(2 * SECOND, true).is_empty());
    assert_eq!(channel.table.due(creature), None);
    assert!(channel.table.has_companions());

    channel.table.keep_companions(&BTreeMap::new());
    assert!(!channel.table.has_companions());
    assert!(channel.table.state(creature).is_none());
}
