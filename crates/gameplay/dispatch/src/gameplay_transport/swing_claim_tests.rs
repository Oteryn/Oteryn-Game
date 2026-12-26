//! The due index of the attack entries: which swings a connection's combat tick takes.

use super::*;
use crate::foundation::{CommandId, CommandRef};
use std::collections::BTreeMap;

const INTERVAL: u64 = 2_000_000;
const TICK: u64 = 250_000;

fn facts() -> TargetFacts {
    TargetFacts {
        present_and_visible: true,
        attackable_kind: true,
        alive: true,
        same_floor: true,
        distance: 1,
        attacker_in_protection_zone: false,
        target_in_protection_zone: false,
        attacker_reentry_protected: false,
        target_reentry_protected: false,
    }
}

fn target() -> ExactActorRef {
    ExactActorRef::transport_fixture(
        WorldId::decode(&uuid(1)).unwrap(),
        ChannelId::decode(&uuid(2)).unwrap(),
    )
}

/// `count` players of one Channel, each with a held target.
fn attackers(count: usize) -> (ChannelRuntimeV1, ChannelAttackStates, Vec<GameSessionId>) {
    let world = WorldId::decode(&uuid(1)).unwrap();
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        count,
        ChannelContentPin::test(world),
    )
    .unwrap();
    let mut attack = ChannelAttackStates::default();
    let sessions = (0..count)
        .map(|index| {
            let mut bytes = uuid(0);
            [bytes[14], bytes[15]] = u16::try_from(index + 1).unwrap().to_be_bytes();
            let session = GameSessionId::decode(&bytes).unwrap();
            let reservation = runtime.reserve_fresh_session(session).unwrap();
            let player = runtime.commit_fresh_session(reservation).unwrap();
            assert!(attack.set_modes(&runtime, player, session, FightModes::DEFAULT));
            hold_target(&mut attack, session, 1);
            session
        })
        .collect();
    (runtime, attack, sessions)
}

fn row(attack: &ChannelAttackStates, session: GameSessionId) -> usize {
    attack
        .entries
        .iter()
        .position(|entry| entry.session == session)
        .unwrap()
}

fn hold_target(attack: &mut ChannelAttackStates, session: GameSessionId, command: u64) {
    let index = row(attack, session);
    let entry = &mut attack.entries[index];
    entry
        .state
        .set_target(
            target(),
            CommandRef::new(session, CommandId::new(command).unwrap()),
            &facts(),
        )
        .unwrap();
    entry.visited_us = None;
}

/// One combat tick: the claimed swings are made unless `blocked` names their session.
fn tick(
    attack: &mut ChannelAttackStates,
    session: GameSessionId,
    now: u64,
    blocked: Option<GameSessionId>,
) -> Vec<GameSessionId> {
    let Some(rows) = attack
        .entries
        .claim(entries::SwingCaller::Tick(session), at(now), INTERVAL)
    else {
        return Vec::new();
    };
    let visited: Vec<_> = rows
        .swinging(&attack.entries)
        .into_iter()
        .map(|entry| entry.session)
        .collect();
    for swinging in &visited {
        if blocked != Some(*swinging) {
            let index = row(attack, *swinging);
            let poll = attack.entries[index]
                .state
                .poll_swing(at(now), INTERVAL, &facts());
            assert!(matches!(poll, crate::combat_attack::SwingPoll::Swing(_)));
        }
    }
    visited
}

/// The model is the scan that every tick made before: all due entries, in entry order.
#[test]
fn indexed_ticks_swing_at_the_same_ticks_as_a_scan_of_every_entry() {
    const PLAYERS: usize = 40;
    let (_runtime, mut attack, sessions) = attackers(PLAYERS);
    let (_other, mut scan, _) = attackers(PLAYERS);
    let times = (T0..T0 + 3 * INTERVAL).step_by((TICK / PLAYERS as u64) as usize);
    for (ticks, now) in times.enumerate() {
        let caller = sessions[ticks % PLAYERS];
        // A player that picks a target again swings no earlier and no later for it.
        if ticks % 97 == 96 {
            for owner in [&mut attack, &mut scan] {
                hold_target(owner, caller, 2 + ticks as u64);
            }
        }
        let made = tick(&mut attack, caller, now, None);
        let due: Vec<_> = scan
            .entries
            .iter()
            .filter(|entry| {
                entry
                    .state
                    .next_due(INTERVAL)
                    .is_none_or(|due| due <= at(now))
            })
            .map(|entry| entry.session)
            .collect();
        for session in &due {
            let index = row(&scan, *session);
            let _ = scan.entries[index]
                .state
                .poll_swing(at(now), INTERVAL, &facts());
        }
        assert_eq!(made, due, "tick {ticks}");
    }
    let clocks = |owner: &ChannelAttackStates| -> BTreeMap<GameSessionId, _> {
        owner
            .entries
            .iter()
            .map(|entry| (entry.session, entry.state.clone()))
            .collect()
    };
    assert_eq!(clocks(&attack), clocks(&scan));
}

/// A swing that a pass had to leave (out of reach, no weapon yet) is asked again by its own tick
/// and by housekeeping, never by each of the other connections.
#[test]
fn a_left_swing_waits_for_its_own_tick_or_housekeeping() {
    let (_runtime, mut attack, sessions) = attackers(2);
    let (left, other) = (sessions[0], sessions[1]);
    assert_eq!(
        tick(&mut attack, other, T0, Some(left)),
        vec![left, other],
        "the first pass takes both"
    );
    assert!(tick(&mut attack, other, T0 + 10_000, Some(left)).is_empty());
    assert_eq!(tick(&mut attack, left, T0 + 20_000, Some(left)), vec![left]);
    assert!(tick(&mut attack, other, T0 + 30_000, Some(left)).is_empty());
    assert_eq!(
        tick(&mut attack, other, T0 + 200_000, Some(left)),
        vec![left],
        "housekeeping asks for every due swing"
    );
    // A new target is a new question: the next tick of anyone takes it.
    hold_target(&mut attack, left, 9);
    assert_eq!(tick(&mut attack, other, T0 + 210_000, None), vec![left]);
}

#[test]
fn removed_moved_and_cleared_entries_leave_no_due_swing() {
    let (_runtime, mut attack, sessions) = attackers(3);
    let taken = attack.entries.swap_remove(0);
    assert_eq!(taken.session, sessions[0]);
    assert!(!attack.entries.holds_session(sessions[0]));
    let index = row(&attack, sessions[1]);
    attack.entries[index].clear_target();
    assert_eq!(tick(&mut attack, sessions[1], T0, None), vec![sessions[2]]);
    attack.entries.push(taken);
    assert_eq!(
        tick(&mut attack, sessions[1], T0 + 1, None),
        vec![sessions[0]]
    );
    let moved = GameSessionId::decode(&uuid(99)).unwrap();
    let index = row(&attack, sessions[0]);
    let actor = attack.entries[index].actor;
    attack.entries.move_session(index, moved);
    assert_eq!(attack.index(actor, moved), Some(index));
    assert_eq!(attack.index(actor, sessions[0]), None);
    attack.entries.retain(|entry| entry.session == moved);
    assert_eq!(attack.index(actor, moved), Some(0));
    assert!(!attack.entries.holds_session(sessions[2]));
    assert_eq!(
        tick(&mut attack, moved, T0 + 1 + INTERVAL, None),
        vec![moved]
    );
}

/// The entries that the claims of one second look at grow with the players, not their square.
#[test]
fn the_claims_of_a_second_grow_with_the_players() {
    let work = |players: usize| {
        let (_runtime, mut attack, sessions) = attackers(players);
        for now in (T0..T0 + INTERVAL).step_by((TICK / players as u64) as usize) {
            let caller = sessions[((now - T0) / (TICK / players as u64)) as usize % players];
            tick(&mut attack, caller, now, None);
        }
        attack.entries.examined
    };
    let (few, many) = (work(50), work(500));
    assert!(many <= few * 12, "50 players: {few}, 500 players: {many}");
}
