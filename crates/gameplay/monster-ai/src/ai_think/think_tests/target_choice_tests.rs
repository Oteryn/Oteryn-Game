//! Whom a monster turns to: the timed target change and an invisible player.
use super::*;

/// The timed change searches again, a distance fighter by the nearest player. Until it falls due the monster keeps the player it already attacks.
#[test]
fn a_timed_target_change_turns_a_distance_fighter_to_the_player_now_nearest() {
    let facts = Facts::new();
    let (first, second) = (actor_n(10), actor_n(11));
    let approaching = [
        [player(10, at(102, 100)), player(11, at(105, 100))],
        [player(10, at(102, 100)), player(11, at(101, 100))],
        [player(10, at(102, 100)), player(11, at(101, 100))],
    ];
    for (chance_ppm, expected) in [
        (1_000_000, [first, first, second]),
        (0, [first, first, first]),
    ] {
        let profile = with_targeting(|targeting| {
            targeting["target_distance_tiles"] = json!(4);
            targeting["change_target"] = json!({"interval_ms":3000,"chance_ppm":chance_ppm});
        });
        let mut state = CreatureAiState::new(rat(), profile, at(100, 100));
        for (sequence, (players, expected)) in (1..).zip(approaching.iter().zip(expected)) {
            let report = think(
                &mut state,
                sequence,
                &facts.at(at(100, 100), 20, players, sequence * 1_000_000),
            );
            assert_eq!(
                (report.target, state.target()),
                (Some(expected), Some(expected)),
                "chance {chance_ppm}, think {sequence}"
            );
        }
    }
}

/// A melee monster draws the next player at random; without a due change it never moves on.
#[test]
fn a_timed_target_change_turns_a_melee_monster_to_the_other_adjacent_player() {
    let facts = Facts::new();
    let profile = with_targeting(|targeting| {
        targeting["change_target"] = json!({"interval_ms":2000,"chance_ppm":1_000_000});
    });
    let players = [player(10, at(101, 100)), player(11, at(99, 100))];
    let mut state = CreatureAiState::new(rat(), profile, at(100, 100));
    let mut held = None;
    let mut turned = 0;
    for sequence in 1..=64 {
        let report = think(
            &mut state,
            sequence,
            &facts.at(at(100, 100), 20, &players, sequence * 1_000_000),
        );
        if held.is_some() && report.target != held {
            assert!(report.target_changed, "think {sequence} changed early");
            turned += 1;
        }
        held = report.target;
        assert!(held.is_some());
    }
    assert!(turned > 0, "no timed change ever reached the other player");
}

#[test]
fn only_a_monster_that_senses_invisibility_acquires_an_invisible_player() {
    let facts = Facts::new();
    let players = [TargetCandidate {
        invisible: true,
        ..player(10, at(101, 100))
    }];
    for (senses, expected) in [(true, Some(actor_n(10))), (false, None)] {
        let profile = with_targeting(|targeting| {
            targeting["sense_invisible"] = json!(senses);
        });
        let mut state = CreatureAiState::new(rat(), profile, at(100, 100));
        let report = think(&mut state, 1, &facts.at(at(100, 100), 20, &players, 0));
        assert_eq!(report.target, expected, "sense_invisible {senses}");
    }
}
