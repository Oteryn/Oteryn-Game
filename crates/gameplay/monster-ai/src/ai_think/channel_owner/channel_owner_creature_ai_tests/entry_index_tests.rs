//! The think table's short answers equal the answers of a look at every row, and what they cost
//! follows the creatures at work and not the creatures of the table.
use super::*;
use crate::ai_think::movement_goal::MovementGoal;
use crate::foundation::ActorLocalId;

fn fixture_actor(index: u32) -> ExactActorRef {
    let mut actor = ExactActorRef::transport_fixture(
        WorldId::decode(&uuid(1)).expect("world"),
        ChannelId::decode(&uuid(2)).expect("channel"),
    );
    actor.0.actor_local_id = ActorLocalId(index);
    actor
}

/// A table of `rows` idle creatures.
fn idle_table(rows: u32) -> (CreatureAiTable, Vec<ExactActorRef>) {
    let profile =
        CreatureBehaviourProfile::project(Some(&rat(1)), &abilities()).expect("rat profile");
    let mut table = CreatureAiTable::default();
    let actors = (1..=rows).map(fixture_actor).collect::<Vec<_>>();
    for actor in &actors {
        table.admit(CreatureAiState::new(*actor, profile.clone(), at(1, 1)), 0);
        table.entry_mut(*actor).expect("entry").due_us = None;
    }
    (table, actors)
}

fn draw(seed: &mut u64, bound: usize) -> usize {
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    usize::try_from(*seed >> 33).expect("small") % bound
}

#[test]
fn random_edits_leave_the_same_answers_as_a_look_at_every_row() {
    let mut seed = 5;
    let (mut table, actors) = idle_table(60);
    for round in 0..2_000 {
        let actor = actors[draw(&mut seed, actors.len())];
        let at_us = |seed: &mut u64| u64::try_from(draw(seed, 40)).expect("small");
        match draw(&mut seed, 6) {
            0 if table.len() > 30 => {
                table.remove(actor);
            }
            1 => {
                let due = (draw(&mut seed, 3) > 0).then(|| at_us(&mut seed));
                if let Some(entry) = table.entry_mut(actor) {
                    entry.due_us = due;
                }
            }
            2 => {
                let due = (draw(&mut seed, 3) > 0).then(|| at_us(&mut seed));
                if let Some(entry) = table.entry_mut(actor) {
                    entry.motion.due = due;
                }
            }
            3 => {
                if let Some(entry) = table.entry_mut(actor) {
                    entry.motion.goal = MovementGoal::WalkBack { spawn: at(3, 3) };
                }
            }
            4 => {
                let pending = at_us(&mut seed);
                if let Some(entry) = table.entry_mut(actor) {
                    entry.motion.pending = Some(pending);
                }
            }
            _ => {
                if let Some(entry) = table.entry_mut(actor) {
                    entry.motion.goal = MovementGoal::Stand;
                    entry.motion.pending = None;
                    entry.motion.due = None;
                }
            }
        }
        let rows = table
            .entries
            .iter()
            .map(|(key, entry)| {
                let motion = &entry.motion;
                let open = motion.pending.is_some()
                    || (motion.due.is_none() && motion.goal != MovementGoal::Stand);
                (*key, entry.due_us, motion.due, motion.pending, open)
            })
            .collect::<Vec<_>>();
        let first_think = rows.iter().filter_map(|row| row.1).min();
        let first_step = rows.iter().filter_map(|row| row.2).min();
        // Half of the rounds ask while the edited rows are still out of the sets.
        if round % 2 == 0 {
            assert_eq!(table.entries.first_think(), first_think);
            assert_eq!(table.entries.first_step(|_| true), first_step);
            assert_eq!(
                table.entries.path_waits(),
                rows.iter().any(|row| row.3.is_some())
            );
        }
        if round % 3 == 0 {
            continue;
        }
        let through = at_us(&mut seed);
        let mut thinks = rows
            .iter()
            .filter_map(|row| Some((row.1?, row.0)))
            .collect::<Vec<_>>();
        thinks.sort_unstable();
        assert_eq!(
            table.entries.thinks().iter().copied().collect::<Vec<_>>(),
            thinks
        );
        assert_eq!(table.pending(), thinks.len());
        assert_eq!(
            table.entries.movement_work(through),
            rows.iter()
                .filter(|row| row.4 || row.2.is_some_and(|due| due <= through))
                .map(|row| row.0)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            table.entries.open(),
            rows.iter()
                .filter(|row| row.4)
                .map(|row| row.0)
                .collect::<Vec<_>>()
        );
        assert_eq!(table.entries.first_think(), first_think);
        assert_eq!(table.entries.first_step(|_| true), first_step);
    }
}

/// The same forty creatures at work in a table of 1,000 and in one of 50,000 give the same rows
/// to a turn, and forgetting the dead reads a bounded part of the table per call.
#[test]
fn the_work_of_a_turn_follows_the_creatures_at_work_and_not_the_table() {
    let mut works = Vec::new();
    for rows in [1_000, 50_000] {
        let (mut table, actors) = idle_table(rows);
        for actor in &actors[..40] {
            let entry = table.entry_mut(*actor).expect("entry");
            entry.due_us = Some(7);
            entry.motion.goal = MovementGoal::WalkBack { spawn: at(3, 3) };
        }
        works.push((
            table.entries.movement_work(u64::MAX).len(),
            table.thinking_actors().len(),
            table.take_due_bounded(7).0.len(),
        ));
        let asked = std::cell::Cell::new(0_usize);
        table.entries.sweep(512, |_| {
            asked.set(asked.get() + 1);
            true
        });
        assert_eq!(asked.get(), 512);
    }
    assert_eq!(works, [(40, 40, 40); 2]);
}

#[test]
fn a_bounded_sweep_reaches_every_row_in_turn() {
    let (mut table, actors) = idle_table(1_300);
    let gone = [actors[3], actors[700], actors[1_299]];
    for _ in 0..3 {
        table
            .entries
            .sweep(512, |entry| !gone.contains(&entry.state.actor()));
    }
    assert_eq!(table.len(), actors.len() - gone.len());
    assert!(gone.iter().all(|actor| table.state(*actor).is_none()));
}
