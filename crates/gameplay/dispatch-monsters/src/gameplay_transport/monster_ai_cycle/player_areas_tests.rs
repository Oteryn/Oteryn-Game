#![allow(clippy::expect_used)]
use super::super::local_target_indices;
use super::*;
use crate::ai_think::targeting::{sees, sees_native};

/// A fixed-seed generator: the same positions on every run.
struct Dice(u64);
impl Dice {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % limit
    }
    fn between(&mut self, low: i32, high: i32) -> i32 {
        let span = u64::try_from(high - low + 1).expect("an ordered range");
        low + i32::try_from(self.below(span)).expect("a small range")
    }
    /// Both sides of zero, and both floor conventions with the surface and the underground.
    fn position(&mut self, side: i32) -> MovementLocalPosition {
        MovementLocalPosition {
            x: self.between(-side, side),
            y: self.between(-side, side),
            floor: i16::try_from(self.between(-15, 15)).expect("a floor"),
        }
    }
}

const fn at(x: i32, y: i32, floor: i16) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor }
}

#[test]
fn x7a_areas_reach_covers_the_native_view() {
    let native = VisibilitySettings::new(23, 23).expect("the native view");
    assert!(i64::from(native.reach()) <= AREA_TILES);
}

/// The swing pass's admission test, against the scan of all players it replaces.
#[test]
fn x7a_areas_admit_the_creatures_the_full_scan_admits() {
    let mut dice = Dice(0x7a01);
    let mut seen = 0_u32;
    for _ in 0..200 {
        let count = dice.below(40);
        let players = (0..count).map(|_| dice.position(60)).collect::<Vec<_>>();
        let areas = PlayerAreas::new(players.iter().copied());
        for _ in 0..100 {
            let creature = dice.position(80);
            let old = players.iter().any(|player| sees_native(creature, *player));
            assert_eq!(areas.any_seen_native(creature), old, "{creature:?}");
            seen += u32::from(old);
        }
    }
    assert!(
        (1_000..19_000).contains(&seen),
        "both answers occur: {seen}"
    );
}

/// Every offset around the edge of the view, floors apart by the largest perspective shift,
/// from creatures on both sides of an area's border and at the ends of the coordinate range.
#[test]
fn x7a_areas_keep_the_edge_of_the_view() {
    for creature in [
        at(0, 0, 7),
        at(-1, 17, 7),
        at(18, -18, 0),
        at(-19, 35, -7),
        at(i32::MAX - 20, i32::MIN + 20, 7),
    ] {
        for floor in [0, 7, 8, -1, -7, -8] {
            for dx in -20..=20 {
                for dy in -20..=20 {
                    let player = at(creature.x + dx, creature.y + dy, floor);
                    assert_eq!(
                        PlayerAreas::new([player]).any_seen_native(creature),
                        sees_native(creature, player),
                        "{creature:?} {player:?}"
                    );
                    if sees(player, creature) {
                        assert_eq!(PlayerAreas::new([player]).near(creature), [0]);
                    }
                }
            }
        }
    }
    let corner = at(i32::MIN, i32::MAX, 7);
    assert!(PlayerAreas::new([corner]).any_seen_native(corner));
}

/// The swing's candidates, nearest first with the index as tie-breaker, above and below the
/// perception limit.
#[test]
fn x7a_areas_give_the_same_swing_candidates() {
    let mut dice = Dice(0x7a02);
    let mut found = 0_usize;
    for round in 0..200 {
        // A crowd on one floor passes the limit of 64 candidates.
        let (count, side, floors) = if round % 2 == 0 {
            (300, 12, 1)
        } else {
            (60, 50, 3)
        };
        let targets = (0..count)
            .map(|_| {
                let mut position = dice.position(side);
                position.floor = 7 - i16::try_from(dice.below(floors)).expect("a floor");
                (position, dice.below(5) == 0, dice.below(5) == 0)
            })
            .collect::<Vec<_>>();
        let areas = PlayerAreas::new(targets.iter().map(|target| target.0));
        for sense_invisible in [false, true] {
            let mut origin = dice.position(side);
            origin.floor = 7;
            let old =
                local_target_indices(origin, sense_invisible, targets.iter().copied().enumerate());
            let new = local_target_indices(
                origin,
                sense_invisible,
                areas
                    .near(origin)
                    .iter()
                    .map(|index| (*index, targets[*index])),
            );
            assert_eq!(new, old, "round {round}");
            found = found.max(old.len());
        }
    }
    assert_eq!(found, 64, "a crowd reaches the limit");
}

/// The work of a pass: hunting groups far from each other look only at their own players, so
/// the comparisons grow with the players and not with their square.
#[test]
fn x7a_areas_look_only_at_the_players_near_the_creature() {
    for groups in [1_usize, 10, 100] {
        let place = |group: usize| i32::try_from(group * 100).expect("a small map");
        let players = (0..groups).flat_map(|group| (0..4).map(move |x| at(place(group) + x, 0, 7)));
        let areas = PlayerAreas::new(players);
        let looked = (0..groups)
            .map(|group| areas.near(at(place(group), 3, 7)).len())
            .sum::<usize>();
        assert_eq!(
            looked,
            groups * 4,
            "the full scan looks {} times",
            groups * groups * 4
        );
        assert!(areas.near(at(50, 0, 7)).is_empty(), "nobody is near");
    }
}

/// The swing pass reads only the creatures around the areas' centres: nobody a player sees, in
/// either view, stands farther from every centre.
#[test]
fn area_centres_reach_every_creature_that_sees_a_player() {
    let mut dice = Dice(0x7a03);
    let mut seen = 0_u32;
    for _ in 0..200 {
        let players = (0..dice.below(12))
            .map(|_| dice.position(90))
            .collect::<Vec<_>>();
        let centres = PlayerAreas::new(players.iter().copied())
            .centres()
            .collect::<Vec<_>>();
        for _ in 0..200 {
            let creature = dice.position(110);
            if !players
                .iter()
                .any(|player| sees_native(creature, *player) || sees(*player, creature))
            {
                continue;
            }
            seen += 1;
            let reach = u32::from(PlayerAreas::CENTRE_REACH);
            assert!(
                centres
                    .iter()
                    .any(|centre| centre.x.abs_diff(creature.x) <= reach
                        && centre.y.abs_diff(creature.y) <= reach),
                "{creature:?}"
            );
        }
    }
    assert!(seen > 500, "players see creatures: {seen}");
}
