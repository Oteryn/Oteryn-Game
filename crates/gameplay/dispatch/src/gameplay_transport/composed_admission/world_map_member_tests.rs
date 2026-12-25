use super::first_by_key;
use std::cell::Cell;
use std::cmp::Ordering;

/// A fixed-seed generator: the same lists on every run.
fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state >> 33
}

#[test]
fn x7a_view_members_answer_like_the_search_of_the_census() {
    let mut dice = 0x7a03;
    for _ in 0..200 {
        // Slots repeat across generations, and now and then a whole key repeats.
        let census = (0..next(&mut dice) % 60)
            .map(|place| ((next(&mut dice) % 40, next(&mut dice) % 3), place))
            .collect::<Vec<_>>();
        let members = first_by_key(census.iter().copied());
        for slot in 0..42 {
            for generation in 0..3 {
                let key = (slot, generation);
                let searched = census
                    .iter()
                    .find(|(candidate, _)| *candidate == key)
                    .map(|(_, place)| *place);
                assert_eq!(members.get(&key).copied(), searched, "{key:?}");
            }
        }
    }
}

/// A key that counts how often it is compared.
struct Counted<'a>(u64, &'a Cell<u64>);
impl Ord for Counted<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.1.set(self.1.get() + 1);
        self.0.cmp(&other.0)
    }
}
impl PartialOrd for Counted<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for Counted<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Counted<'_> {}

/// One view of a crowd: every player of the census is visible and looked up once.
#[test]
// The counter inside a key takes no part in its order.
#[allow(clippy::mutable_key_type)]
fn x7a_view_members_cost_does_not_grow_with_the_crowd_squared() {
    let work = |players: u64| {
        let compared = Cell::new(0);
        let members = first_by_key((0..players).map(|player| (Counted(player, &compared), ())));
        for player in 0..players {
            assert!(members.contains_key(&Counted(player, &compared)));
        }
        compared.get()
    };
    let (small, large) = (work(50), work(500));
    assert!(
        large < small * 30,
        "ten times the players, {small} and {large} comparisons"
    );
    assert!(large < 500 * 500 / 4, "{large} comparisons");
}
