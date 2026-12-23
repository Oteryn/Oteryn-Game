use super::*;
use crate::ai_think::targeting::{creatures_seeing, sees_native};

/// The creatures found by looking around the players are exactly those the full product of
/// creatures and players finds, on every Tibia floor, on native floors and after removals.
#[test]
fn creatures_seeing_players_equal_the_full_product() {
    let mut channel = Channel::with_capacity(400);
    let mut state = 7_u64;
    let mut below = |bound: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % bound
    };
    let mut creatures = Vec::new();
    let mut woken = 0;
    for round in 0..40 {
        // A Channel's map uses one floor convention; see `VisibilityPosition`.
        let native = round % 2 == 1;
        let mut cell = |spread: u64| {
            let floor = below(16) as i16;
            MovementLocalPosition {
                x: below(spread) as i32 - 60,
                y: below(spread) as i32 - 60,
                floor: if native { -floor } else { floor },
            }
        };
        for _ in 0..8 {
            creatures.push(
                channel
                    .runtime
                    .admit_pinned_test_creature(cell(160))
                    .expect("creature"),
            );
        }
        let players = [cell(160), cell(160), cell(160)];
        if round % 3 == 0 {
            let gone = creatures.swap_remove(below(creatures.len() as u64) as usize);
            channel.runtime.remove_test_actor(gone).expect("removed");
        }
        let expected: std::collections::BTreeSet<_> = channel
            .runtime
            .positioned_melee_census()
            .expect("census")
            .iter()
            .filter(|(_, _, session)| session.is_none())
            .filter(|(_, at, _)| {
                players
                    .iter()
                    .any(|player| sees_native(at.position(), *player))
            })
            .map(|(actor, ..)| (actor.actor_local_id(), actor.actor_local_generation()))
            .collect();
        woken += expected.len();
        assert_eq!(creatures_seeing(&channel.runtime, &players), expected);
    }
    assert!(woken > 0, "the cases reach a creature in view");
}
