//! Interim Game-owned door-appearance registry (MAP-DOOR-1).
//!
//! Which Item appearances are plain doors is, in the end, Game-owned LocalObject behavior data
//! (`WORLD_INTERACTION0` §3.1/§4) served by the item-profile packet. Until that packet lands, this
//! registry is the one place that answers it; it is to be superseded by that data. Recognition
//! goes through [`open_of`] and [`key_door_of`], so replacing the source touches nothing else.

/// Source-qualified forms missing native Door profiles. Crystal 201189f8
/// data/libs/tables/doors.lua supplies the pairs/triples. Its appearance flags
/// and the pinned Global 15.30 client agree on solidity and immobility. The
/// Channel DoorBook uses its existing closed-door projectile convention.
pub(super) fn qualified_startup_door_solidity(appearance: u16) -> Option<bool> {
    if CATALOGUE.startup_solid.binary_search(&appearance).is_ok() {
        Some(true)
    } else {
        CATALOGUE
            .startup_open
            .binary_search(&appearance)
            .is_ok()
            .then_some(false)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: &'a str,
    door_pairs: Vec<(u32, u32)>,
    level_doors: Vec<(u32, u32)>,
    quest_doors: Vec<(u32, u32)>,
    startup_solid: Vec<u16>,
    startup_open: Vec<u16>,
    sight_open: Vec<u32>,
}

// A malformed embedded catalogue is a build defect.
#[allow(clippy::expect_used)]
static CATALOGUE: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../../content/movement/doors.json"))
        .expect("invalid embedded doors catalogue")
});

// Crystal 201189f8 data/libs/tables/doors.lua:8-82. Keep the explicit triples: several families
// have nonconsecutive ids, and some locked ids also appear in the legacy plain registry.
pub(super) const KEY_DOORS: &[(u32, u32, u32)] = &[
    (1628, 1629, 1630),
    (1631, 1632, 1633),
    (1650, 1651, 1652),
    (1653, 1654, 1655),
    (1668, 1669, 1670),
    (1671, 1672, 1673),
    (1682, 1683, 1684),
    (1691, 1692, 1693),
    (4912, 5007, 4911),
    (4913, 5006, 4914),
    (5097, 5098, 5099),
    (5106, 5107, 5108),
    (5115, 5116, 5117),
    (5124, 5125, 5126),
    (5133, 5134, 5135),
    (5136, 5137, 5138),
    (5139, 5140, 5141),
    (5142, 5143, 5144),
    (5277, 5278, 5279),
    (5280, 5281, 5282),
    (5732, 5733, 5734),
    (5735, 5736, 5737),
    (6191, 6192, 6193),
    (6194, 6195, 6196),
    (6248, 6249, 6250),
    (6251, 6252, 6253),
    (6799, 6795, 6796),
    (6801, 6797, 6798),
    (6891, 6892, 6893),
    (6900, 6901, 6902),
    (7033, 7034, 7035),
    (7042, 7043, 7044),
    (7711, 7712, 7713),
    (7714, 7715, 7716),
    (8249, 8250, 8251),
    (8252, 8253, 8254),
    (8351, 8352, 8353),
    (8354, 8355, 8356),
    (9351, 9352, 9353),
    (9354, 9355, 9356),
    (9551, 9552, 9553),
    (9560, 9561, 9562),
    (9858, 9859, 9860),
    (9867, 9868, 9869),
    (11136, 11137, 11138),
    (11143, 11144, 11145),
    (11232, 11233, 11234),
    (11241, 11242, 11243),
    (13135, 13136, 13137),
    (17560, 17561, 17562),
    (17569, 17570, 17571),
    (17700, 17701, 17702),
    (17709, 17710, 17711),
    (17993, 17994, 17995),
    (18002, 18003, 18004),
    (20444, 20443, 20445),
    (20453, 20452, 20454),
    (23873, 23874, 23877),
    (23875, 23876, 23878),
    (28364, 28365, 28368),
    (28366, 28367, 28369),
    (30772, 30773, 30776),
    (30774, 30775, 30777),
    (33633, 33632, 33636),
    (33635, 33634, 33637),
    (37982, 37981, 37985),
    (37984, 37983, 37986),
    (39935, 39934, 39938),
    (39937, 39936, 39939),
    (44914, 44913, 44917),
    (44916, 44915, 44918),
    (49731, 49732, 49735),
    (49733, 49734, 49736),
];

/// Locked and unlocked closed appearances for a key door's authored appearance.
pub(super) fn key_closed_forms(appearance: u32) -> Option<(u32, u32)> {
    KEY_DOORS.iter().find_map(|&(locked, closed, _)| {
        (appearance == locked || appearance == closed).then_some((closed, locked))
    })
}

/// The open appearance and initial lock predicate of a source locked/closed key door.
pub(super) fn key_door_of(appearance: u32) -> Option<(u32, bool)> {
    KEY_DOORS.iter().find_map(|&(locked, closed, open)| {
        if appearance == locked {
            Some((open, true))
        } else if appearance == closed {
            Some((open, false))
        } else {
            None
        }
    })
}

/// The open appearance of a Global level door. Its placed action id is `1000 + level`.
pub(super) fn level_door_of(appearance: u32) -> Option<u32> {
    level_door_pair(appearance, false)
}

fn level_door_pair(appearance: u32, reverse: bool) -> Option<u32> {
    CATALOGUE.level_doors.iter().find_map(|&(closed, open)| {
        if reverse {
            (open == appearance).then_some(closed)
        } else {
            (closed == appearance).then_some(open)
        }
    })
}

/// The open appearance of a Global quest door. The placed action id names the
/// Character storage value which must differ from `-1`.
pub(super) fn quest_door_of(appearance: u32) -> Option<u32> {
    quest_door_pair(appearance, false)
}

fn quest_door_pair(appearance: u32, reverse: bool) -> Option<u32> {
    CATALOGUE.quest_doors.iter().find_map(|&(closed, open)| {
        if reverse {
            (open == appearance).then_some(closed)
        } else {
            (closed == appearance).then_some(open)
        }
    })
}

/// The open id of closed door item `closed`, if it is a plain door.
pub fn open_of(closed: u32) -> Option<u32> {
    let found = CATALOGUE
        .door_pairs
        .binary_search_by_key(&closed, |(closed, _)| *closed)
        .ok()?;
    Some(CATALOGUE.door_pairs[found].1)
}

/// Crystal's custom door action closes a shared open pose using the first matching pair.
pub(super) fn plain_closed_of(open_id: u32) -> Option<u32> {
    CATALOGUE
        .door_pairs
        .iter()
        .find_map(|&(closed, open)| (open == open_id).then_some(closed))
}

/// Explicit exceptions to the ordinary closed-door collision policy.
pub(super) fn closed_collision(id: u32) -> (bool, bool) {
    // Crystal 201189f8 appearances.dat and items.xml: unblocked counter, sight-open gates.
    match id {
        18025 => (false, false),
        _ if CATALOGUE.sight_open.binary_search(&id).is_ok() => (true, false),
        _ => (true, true),
    }
}

/// Canonical closed pose of any registered open counterpart.
pub(super) fn closed_of(open_id: u32) -> Option<u32> {
    level_door_pair(open_id, true)
        .or_else(|| quest_door_pair(open_id, true))
        .or_else(|| {
            KEY_DOORS
                .iter()
                .find_map(|&(_, closed, open)| (open == open_id).then_some(closed))
        })
        .or_else(|| plain_closed_of(open_id))
}

#[cfg(test)]
#[test]
fn door_catalogue_invariants() {
    assert_eq!(CATALOGUE.door_pairs.len(), 206);
    assert_eq!(KEY_DOORS.len(), 73);
    assert_eq!(CATALOGUE.level_doors.len(), 51);
    assert_eq!(CATALOGUE.quest_doors.len(), 63);
    assert_eq!(CATALOGUE.startup_solid.len(), 23);
    assert_eq!(CATALOGUE.startup_open.len(), 15);
    assert_eq!(CATALOGUE.sight_open.len(), 11);
    assert!(CATALOGUE.door_pairs.windows(2).all(|w| w[0] < w[1]));
    assert!(KEY_DOORS.windows(2).all(|w| w[0] < w[1]));
    assert!(CATALOGUE.level_doors.windows(2).all(|w| w[0] < w[1]));
    assert!(CATALOGUE.quest_doors.windows(2).all(|w| w[0] < w[1]));
    assert!(CATALOGUE.startup_solid.windows(2).all(|w| w[0] < w[1]));
    assert!(CATALOGUE.startup_open.windows(2).all(|w| w[0] < w[1]));
    assert!(CATALOGUE.sight_open.windows(2).all(|w| w[0] < w[1]));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m06q_quest_families_include_the_remaining_donor_doors() {
        for (closed, open) in [(5745, 5746), (51285, 51286), (51287, 51288)] {
            assert_eq!(quest_door_of(closed), Some(open));
        }
    }

    #[test]
    fn key_door_predicates_cover_every_source_triple() {
        let mut appearances = std::collections::BTreeSet::new();
        for &(locked, closed, open) in KEY_DOORS {
            assert!(appearances.insert(locked));
            assert!(appearances.insert(closed));
            assert_eq!(key_door_of(locked), Some((open, true)));
            assert_eq!(key_door_of(closed), Some((open, false)));
            assert_eq!(key_door_of(open), None);
        }
        // Source irregular triples must win over the old consecutive pair registry.
        assert_eq!(key_door_of(20444), Some((20445, true)));
        assert_eq!(key_door_of(5007), Some((4911, false)));
        assert_eq!(key_door_of(1638), None);
    }

    #[test]
    fn pairs_are_ascending_with_exact_irregular_poses() {
        assert!(
            CATALOGUE
                .door_pairs
                .windows(2)
                .all(|pair| pair[0].0 < pair[1].0)
        );
        let irregular: Vec<_> = CATALOGUE
            .door_pairs
            .iter()
            .copied()
            .filter(|(closed, open)| *open != closed + 1)
            .collect();
        assert_eq!(
            irregular,
            [
                (11705, 11708),
                (11714, 11716),
                (24903, 28520),
                (30833, 30837),
                (30834, 30837),
                (30835, 30838),
                (30836, 30838),
                (30849, 30853),
                (30850, 30854),
                (30851, 30855),
                (30852, 30856),
                (31494, 31496),
                (31495, 31497),
                (39660, 39666),
                (39661, 39667),
                (48495, 48497),
                (48496, 48498),
                (48499, 48501),
                (48500, 48502),
                (48520, 48524),
                (48522, 48526),
                (48528, 48530),
                (48529, 48531),
                (49678, 49682),
                (49679, 49682),
                (49680, 49683),
                (49681, 49683),
                (49684, 49688),
                (49685, 49688),
                (49686, 49689),
                (49687, 49689),
            ]
        );
        assert!(CATALOGUE.door_pairs.len() > 100);
        assert_eq!(open_of(1629), Some(1630));
        assert_eq!(open_of(1628), None);
    }

    #[test]
    fn closed_5733_and_5735_block_movement_and_allow_projectiles() {
        for appearance in [5733, 5735] {
            assert_eq!(closed_collision(appearance), (true, false));
        }
    }
}
