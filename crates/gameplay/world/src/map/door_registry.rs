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
    match appearance {
        1678 | 1680 | 1687 | 1696 | 5106 | 5115 | 5120 | 5124 | 5129 | 5291 | 5293 | 6194
        | 6251 | 6262 | 7033 | 7034 | 7711 | 7714 | 8365 | 9565 | 9863 | 11237 | 36547 => {
            Some(true)
        }
        1679 | 1681 | 1688 | 1697 | 5121 | 5130 | 5292 | 5294 | 6263 | 7035 | 8366 | 9566
        | 9864 | 11238 | 36548 => Some(false),
        _ => None,
    }
}

/// Plain door pairs in closed-id order. Crystal 201189f8 data/libs/tables/doors.lua:85-191
/// supplies the irregular and shared poses.
const DOOR_PAIRS: &[(u32, u32)] = &[
    (1629, 1630),
    (1632, 1633),
    (1638, 1639),
    (1640, 1641),
    (1642, 1643),
    (1644, 1645),
    (1651, 1652),
    (1654, 1655),
    (1656, 1657),
    (1658, 1659),
    (1660, 1661),
    (1662, 1663),
    (1669, 1670),
    (1672, 1673),
    (1674, 1675),
    (1676, 1677),
    (1683, 1684),
    (1685, 1686),
    (1689, 1690),
    (1692, 1693),
    (1694, 1695),
    (1698, 1699),
    (2177, 2178),
    (2179, 2180),
    (5082, 5083),
    (5084, 5085),
    (5098, 5099),
    (5100, 5101),
    (5104, 5105),
    (5107, 5108),
    (5109, 5110),
    (5113, 5114),
    (5116, 5117),
    (5118, 5119),
    (5122, 5123),
    (5125, 5126),
    (5127, 5128),
    (5131, 5132),
    (5134, 5135),
    (5137, 5138),
    (5140, 5141),
    (5143, 5144),
    (5278, 5279),
    (5281, 5282),
    (5283, 5284),
    (5285, 5286),
    (5287, 5288),
    (5289, 5290),
    (5514, 5515),
    (5516, 5517),
    (5733, 5734),
    (5736, 5737),
    (5745, 5746),
    (6192, 6193),
    (6195, 6196),
    (6197, 6198),
    (6199, 6200),
    (6201, 6202),
    (6203, 6204),
    (6249, 6250),
    (6252, 6253),
    (6254, 6255),
    (6256, 6257),
    (6258, 6259),
    (6260, 6261),
    (6892, 6893),
    (6894, 6895),
    (6898, 6899),
    (6901, 6902),
    (6903, 6904),
    (6907, 6908),
    (7034, 7035),
    (7036, 7037),
    (7040, 7041),
    (7043, 7044),
    (7045, 7046),
    (7049, 7050),
    (7054, 7055),
    (7056, 7057),
    (7712, 7713),
    (7715, 7716),
    (7717, 7718),
    (7719, 7720),
    (7721, 7722),
    (7723, 7724),
    (7868, 7869),
    (8255, 8256),
    (8257, 8258),
    (8259, 8260),
    (8261, 8262),
    (8357, 8358),
    (8359, 8360),
    (8361, 8362),
    (8363, 8364),
    (9352, 9353),
    (9355, 9356),
    (9357, 9358),
    (9359, 9360),
    (9361, 9362),
    (9363, 9364),
    (9552, 9553),
    (9554, 9555),
    (9558, 9559),
    (9561, 9562),
    (9563, 9564),
    (9567, 9568),
    (9859, 9860),
    (9865, 9866),
    (9868, 9869),
    (9874, 9875),
    (11137, 11138),
    (11141, 11142),
    (11144, 11145),
    (11148, 11149),
    (11239, 11240),
    (11242, 11243),
    (11248, 11249),
    (11705, 11708),
    (11714, 11716),
    (12033, 12034),
    (12035, 12036),
    (12249, 12250),
    (13136, 13137),
    (13143, 13144),
    (15687, 15688),
    (15890, 15891),
    (15892, 15893),
    (17561, 17562),
    (17563, 17564),
    (17567, 17568),
    (17570, 17571),
    (17572, 17573),
    (17576, 17577),
    (17701, 17702),
    (17703, 17704),
    (17707, 17708),
    (17710, 17711),
    (17712, 17713),
    (17716, 17717),
    (17994, 17995),
    (17996, 17997),
    (18000, 18001),
    (18003, 18004),
    (18005, 18006),
    (18009, 18010),
    (18025, 18026),
    (20444, 20445),
    (20446, 20447),
    (20450, 20451),
    (20453, 20454),
    (20455, 20456),
    (20459, 20460),
    (22502, 22503),
    (22504, 22505),
    (22506, 22507),
    (22508, 22509),
    (24541, 24542),
    (24543, 24544),
    (24903, 28520),
    (28519, 28520),
    (30041, 30042),
    (30043, 30044),
    (30045, 30046),
    (30047, 30048),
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
    (31568, 31569),
    (31570, 31571),
    (31663, 31664),
    (31665, 31666),
    (33271, 33272),
    (33273, 33274),
    (34221, 34222),
    (34223, 34224),
    (39660, 39666),
    (39661, 39667),
    (42627, 42628),
    (42744, 42745),
    (43953, 43954),
    (44916, 44917),
    (48495, 48497),
    (48496, 48498),
    (48499, 48501),
    (48500, 48502),
    (48520, 48524),
    (48522, 48526),
    (48523, 48524),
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
    (50284, 50285),
];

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
    const LEVEL_DOORS: &[(u32, u32)] = &[
        (1646, 1647),
        (1648, 1649),
        (1664, 1665),
        (1666, 1667),
        (1678, 1679),
        (1680, 1681),
        (1687, 1688),
        (1696, 1697),
        (5102, 5103),
        (5111, 5112),
        (5120, 5121),
        (5129, 5130),
        (5291, 5292),
        (5293, 5294),
        (6205, 6206),
        (6207, 6208),
        (6262, 6263),
        (6264, 6265),
        (6896, 6897),
        (6905, 6906),
        (7038, 7039),
        (7047, 7048),
        (7725, 7726),
        (7727, 7728),
        (8263, 8264),
        (8265, 8266),
        (8365, 8366),
        (8367, 8368),
        (9365, 9366),
        (9367, 9368),
        (9556, 9557),
        (9565, 9566),
        (9863, 9864),
        (9872, 9873),
        (11139, 11140),
        (11146, 11147),
        (11237, 11238),
        (11246, 11247),
        (12033, 12034),
        (17565, 17566),
        (17574, 17575),
        (17705, 17706),
        (17714, 17715),
        (17998, 17999),
        (18007, 18008),
        (20448, 20449),
        (20457, 20458),
        (30033, 30035),
        (30034, 30036),
        (30037, 30039),
        (30038, 30040),
    ];
    LEVEL_DOORS.iter().find_map(|&(closed, open)| {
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
    const QUEST_DOORS: &[(u32, u32)] = &[
        (1642, 1643),
        (1644, 1645),
        (1660, 1661),
        (1662, 1663),
        (1674, 1675),
        (1676, 1677),
        (1689, 1690),
        (1698, 1699),
        (5104, 5105),
        (5113, 5114),
        (5122, 5123),
        (5131, 5132),
        (5287, 5288),
        (5289, 5290),
        // Crystal 201189f data/libs/tables/doors.lua:208.
        (5745, 5746),
        (5749, 5748),
        (6201, 6202),
        (6203, 6204),
        (6258, 6259),
        (6260, 6261),
        (6898, 6899),
        (6907, 6908),
        (7040, 7041),
        (7049, 7050),
        (7721, 7722),
        (7723, 7724),
        (8259, 8260),
        (8261, 8262),
        (8361, 8362),
        (8363, 8364),
        (9361, 9362),
        (9363, 9364),
        (9558, 9559),
        (9567, 9568),
        (9865, 9866),
        (9874, 9875),
        (11148, 11149),
        (11239, 11240),
        (11248, 11249),
        (17567, 17568),
        (17576, 17577),
        (17707, 17708),
        (17716, 17717),
        (18000, 18001),
        (18009, 18010),
        (20450, 20451),
        (20459, 20460),
        (22506, 22507),
        (22508, 22509),
        (28658, 28885),
        (28659, 28886),
        (30041, 30042),
        (30043, 30044),
        (30045, 30046),
        (30047, 30048),
        (31568, 31569),
        (31570, 31571),
        (36547, 36548),
        (39351, 39353),
        (39352, 39354),
        (42744, 42745),
        // Crystal 201189f data/libs/tables/doors.lua:255-256.
        (51285, 51286),
        (51287, 51288),
    ];
    QUEST_DOORS.iter().find_map(|&(closed, open)| {
        if reverse {
            (open == appearance).then_some(closed)
        } else {
            (closed == appearance).then_some(open)
        }
    })
}

/// The open id of closed door item `closed`, if it is a plain door.
pub fn open_of(closed: u32) -> Option<u32> {
    let found = DOOR_PAIRS
        .binary_search_by_key(&closed, |(closed, _)| *closed)
        .ok()?;
    Some(DOOR_PAIRS[found].1)
}

/// Crystal's custom door action closes a shared open pose using the first matching pair.
pub(super) fn plain_closed_of(open_id: u32) -> Option<u32> {
    DOOR_PAIRS
        .iter()
        .find_map(|&(closed, open)| (open == open_id).then_some(closed))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DoorData {
    unblocked_counter: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static DOOR: std::sync::LazyLock<DoorData> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/movement/door-collision.json"
    ))
    .expect("invalid movement/door-collision")
});

#[test]
fn door_content_loads() {
    assert!(DOOR.unblocked_counter > 0);
}

/// Explicit exceptions to the ordinary closed-door collision policy.
pub(super) fn closed_collision(id: u32) -> (bool, bool) {
    // Crystal 201189f8 appearances.dat and items.xml: unblocked counter, sight-open gates.
    match id {
        _ if id == DOOR.unblocked_counter => (false, false),
        2177 | 2179 | 5733 | 5735 | 39934..=39937 | 49684..=49686 => (true, false),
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
        assert!(DOOR_PAIRS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        let irregular: Vec<_> = DOOR_PAIRS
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
        assert!(DOOR_PAIRS.len() > 100);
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
