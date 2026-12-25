use super::*;
use crate::movement::speed::{EngineeringGroundSpeed, creature_speed_fixture::Native};

#[test]
fn sixty_five_creature_requests_wait_in_deadline_then_exact_actor_order() {
    for delay_first in [false, true] {
        let mut channel = Channel::with_capacity(66);
        let mut actors = Vec::new();
        for _ in 0..65 {
            let actor = channel.admit(at(64, 64), 0);
            channel.table.entry_mut(actor).expect("entry").state.spawn = Some(at(114, 114));
            actors.push(actor);
        }
        actors.sort_by_key(|actor| (actor.actor_local_id(), actor.actor_local_generation()));
        let blocking = BTreeSet::from([crate::content::LogicalCell {
            x: 114,
            y: 114,
            z: 7,
        }]);
        let sources: Vec<_> = actors
            .iter()
            .map(|actor| Native {
                actor: *actor,
                base: 67,
                pin: channel.runtime.content_pin().server_artifact_digest(),
            })
            .collect();
        let navigation = channel.runtime.content_pin().map_revision_digest();
        assert!(channel.path_budget.admits(0, false, false));
        for _ in 0..64 {
            channel.path_budget.charge(false, 1024);
        }
        channel.table.run_due_thinks(
            &mut channel.runtime,
            0,
            &channel.root,
            &channel.revisions,
            &[],
        );
        channel.table.drive_movement(
            &mut channel.runtime,
            &channel.cells,
            &blocking,
            navigation,
            &sources,
            &EngineeringGroundSpeed,
            &channel.root,
            &[],
            0,
            &mut channel.path_budget,
            false,
        );
        assert!(
            actors
                .iter()
                .all(|actor| channel.table.entry(*actor).expect("entry").motion.pending == Some(0))
        );
        if delay_first {
            channel
                .table
                .entry_mut(actors[0])
                .expect("first actor")
                .motion
                .pending = Some(1);
        }
        channel.table.drive_movement(
            &mut channel.runtime,
            &channel.cells,
            &blocking,
            navigation,
            &sources,
            &EngineeringGroundSpeed,
            &channel.root,
            &[],
            50_000,
            &mut channel.path_budget,
            false,
        );
        let waiting: Vec<_> = actors
            .iter()
            .filter(|actor| {
                channel
                    .table
                    .entry(**actor)
                    .expect("entry")
                    .motion
                    .pending
                    .is_some()
            })
            .copied()
            .collect();
        assert_eq!(waiting, [actors[if delay_first { 0 } else { 64 }]]);
        assert_eq!(channel.path_budget.charged_work(), 65_536);
        channel.table.drive_movement(
            &mut channel.runtime,
            &channel.cells,
            &blocking,
            navigation,
            &sources,
            &EngineeringGroundSpeed,
            &channel.root,
            &[],
            100_000,
            &mut channel.path_budget,
            false,
        );
        assert!(actors.iter().all(|actor| {
            channel
                .table
                .entry(*actor)
                .expect("entry")
                .motion
                .pending
                .is_none()
        }));
        assert_eq!(channel.path_budget.charged_work(), 1024);
    }
}

#[test]
fn a_failed_chase_search_researches_targets_on_the_next_think() {
    let mut channel = Channel::new();
    let creature = channel.admit(at(110, 100), 0);
    channel.thinks(0, false);
    assert!(channel.table.state(creature).expect("state").unreachable);
    let session = GameSessionId::decode(&uuid(5)).expect("second session");
    let reservation = channel
        .runtime
        .reserve_fresh_session(session)
        .expect("reserve");
    let other = channel
        .runtime
        .commit_fresh_session(reservation)
        .expect("second player");
    channel
        .runtime
        .initialize_pinned_test_position(other, at(112, 100))
        .expect("nearer candidate");
    let players: Vec<_> = [channel.player, other]
        .into_iter()
        .map(|actor| TargetCandidate {
            actor,
            position: channel.position(actor),
            eligible: true,
            invisible: false,
            recifar_disguise: false,
            health: 100,
            damage: 0,
        })
        .collect();
    channel.advance_movement(SECOND, true);
    let reports = channel.table.run_due_thinks(
        &mut channel.runtime,
        SECOND,
        &channel.root,
        &channel.revisions,
        &players,
    );
    assert_eq!(reports[0].1.target, Some(other));
    assert!(!channel.table.state(creature).expect("state").unreachable);
    channel.advance_movement(SECOND, true);
    assert!(
        channel
            .table
            .entry(creature)
            .expect("entry")
            .motion
            .route
            .is_some()
    );
}

/// CREATURE-AI-0 §4.3 item 2: in a one-tile corridor a second player bars the way to the target.
#[test]
fn a_chase_barred_by_another_player_turns_to_that_player() {
    let mut channel = Channel::new();
    let player_at = channel.position(channel.player);
    let creature = channel.admit(at(player_at.x + 4, player_at.y), 0);
    let session = GameSessionId::decode(&uuid(5)).expect("second session");
    let reservation = channel
        .runtime
        .reserve_fresh_session(session)
        .expect("reserve");
    let other = channel
        .runtime
        .commit_fresh_session(reservation)
        .expect("second player");
    channel
        .runtime
        .initialize_pinned_test_position(other, at(player_at.x + 3, player_at.y))
        .expect("corridor position");
    let corridor: BTreeSet<_> = (0..128)
        .flat_map(|x| (0..128).map(move |y| crate::content::LogicalCell { x, y, z: 7 }))
        .filter(|cell| cell.y != player_at.y)
        .collect();
    let candidate = |channel: &Channel, actor| TargetCandidate {
        actor,
        position: channel.position(actor),
        eligible: true,
        invisible: false,
        recifar_disguise: false,
        health: 100,
        damage: 0,
    };
    let caster = candidate(&channel, channel.player);
    let both = [caster, candidate(&channel, other)];
    // Only the caster is a target at first, as under Challenge; then both are.
    let reports = channel.table.run_due_thinks(
        &mut channel.runtime,
        0,
        &channel.root,
        &channel.revisions,
        &both[..1],
    );
    assert_eq!(reports[0].1.target, Some(channel.player));
    let started = channel.position(creature);
    channel.advance_movement_over(SECOND - 1, &corridor, &both);
    assert_eq!(channel.position(creature), started);
    assert!(channel.table.state(creature).expect("state").unreachable);
    let reports = channel.table.run_due_thinks(
        &mut channel.runtime,
        SECOND,
        &channel.root,
        &channel.revisions,
        &both,
    );
    assert_eq!(reports[0].1.target, Some(other));
}

#[test]
fn walk_back_installs_and_executes_a_detour_around_a_blocked_corner() {
    let mut channel = Channel::new();
    let creature = channel.admit(at(90, 100), 0);
    let spawn = at(91, 101);
    channel
        .table
        .entry_mut(creature)
        .expect("entry")
        .state
        .spawn = Some(spawn);
    let blocking = BTreeSet::from([
        crate::content::LogicalCell {
            x: 91,
            y: 100,
            z: 7,
        },
        crate::content::LogicalCell {
            x: 90,
            y: 101,
            z: 7,
        },
    ]);
    let sources = vec![Native {
        actor: creature,
        base: 67,
        pin: channel.runtime.content_pin().server_artifact_digest(),
    }];
    let navigation = channel.runtime.content_pin().map_revision_digest();
    channel.table.run_due_thinks(
        &mut channel.runtime,
        0,
        &channel.root,
        &channel.revisions,
        &[],
    );
    let mut now = 0;
    for _ in 0..8 {
        channel.table.drive_movement(
            &mut channel.runtime,
            &channel.cells,
            &blocking,
            navigation,
            &sources,
            &EngineeringGroundSpeed,
            &channel.root,
            &[],
            now,
            &mut channel.path_budget,
            false,
        );
        let Some(due) = channel.table.entry(creature).expect("entry").motion.due else {
            break;
        };
        now = due;
    }
    assert_eq!(channel.position(creature), spawn);
}

#[test]
fn a_blocked_corner_is_passed_by_one_diagonal_step_that_costs_three() {
    let mut channel = Channel::new();
    let creature = channel.admit(at(90, 100), 0);
    channel
        .table
        .entry_mut(creature)
        .expect("entry")
        .state
        .spawn = Some(at(92, 101));
    let blocking = BTreeSet::from([
        crate::content::LogicalCell {
            x: 91,
            y: 100,
            z: 7,
        },
        crate::content::LogicalCell {
            x: 90,
            y: 101,
            z: 7,
        },
    ]);
    let sources = vec![Native {
        actor: creature,
        base: 67,
        pin: channel.runtime.content_pin().server_artifact_digest(),
    }];
    let navigation = channel.runtime.content_pin().map_revision_digest();
    channel.table.run_due_thinks(
        &mut channel.runtime,
        0,
        &channel.root,
        &channel.revisions,
        &[],
    );
    let mut now = 0;
    let mut dues = Vec::new();
    for expected in [at(90, 100), at(91, 101)] {
        channel.table.drive_movement(
            &mut channel.runtime,
            &channel.cells,
            &blocking,
            navigation,
            &sources,
            &EngineeringGroundSpeed,
            &channel.root,
            &[],
            now,
            &mut channel.path_budget,
            false,
        );
        assert_eq!(channel.position(creature), expected);
        now = channel
            .table
            .entry(creature)
            .expect("entry")
            .motion
            .due
            .expect("step timer");
        dues.push(now);
    }
    // The wait after the diagonal step is three times the cardinal wait before it.
    assert_eq!(dues[1] - dues[0], 3 * dues[0]);
    assert_eq!(
        channel
            .table
            .state(creature)
            .expect("state")
            .attack_facing(),
        crate::movement::CardinalStep::East
    );
}
