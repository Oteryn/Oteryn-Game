use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
use oteryn_gameplay_entities::rashid_schedule::{RASHID_NPC_KEY, rotate_placements};

const DAY_MS: i64 = 86_400_000;
// Crystal 201189f8, data-global/scripts/globalevents/spawn/rashid.lua:2-8.
// Ordered from Unix day zero (Thursday). Oteryn uses UTC midnight for the donor's
// local-calendar switch at 00:01 (lines 41 and 59).
const ANCHORS: [(u16, u16, i8); 7] = [
    (33_066, 32_879, 6),
    (33_235, 32_483, 7),
    (33_166, 31_810, 6),
    (32_328, 31_782, 6),
    (32_207, 31_155, 7),
    (32_300, 32_837, 7),
    (32_577, 32_753, 7),
];

#[test]
fn f_w05c_rashid_placement_switches_crystal_anchors_at_utc_midnight() {
    let anchors = ANCHORS.map(|(x, y, z)| NpcPlacement {
        x,
        y,
        floor: -z,
        direction: MovementFacing::South,
    });
    let mut placements = anchors.to_vec();
    placements.sort_unstable_by_key(|at| (at.floor, at.y, at.x));
    let source = NpcPlacementTable {
        npcs: vec![NpcPlacements {
            key: RASHID_NPC_KEY.into(),
            placements,
        }],
    };
    for (day, (&before, &after)) in
        (1_i64..).zip(anchors.iter().zip(anchors.iter().cycle().skip(1)))
    {
        let midnight = day * DAY_MS;
        for (now, expected) in [(midnight - 1, before), (midnight, after)] {
            let mut table = source.clone();
            rotate_placements(&mut table, now);
            assert_eq!(
                table.npcs,
                [NpcPlacements {
                    key: RASHID_NPC_KEY.into(),
                    placements: vec![expected],
                }],
                "UTC timestamp {now}"
            );
        }
    }
}
