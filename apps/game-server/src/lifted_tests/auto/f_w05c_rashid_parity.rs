use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
use oteryn_gameplay_entities::rashid_schedule::{RASHID_NPC_KEY, rotate_placements};

const DAY_MS: i64 = 86_400_000;
// Crystal 201189f8, data-global/scripts/globalevents/spawn/rashid.lua:2-8.
// Ordered from Unix day zero (Thursday). Oteryn follows Global and switches at the
// 10:00 CET server save, 09:00 UTC in the January 1970 days checked here.
const SERVER_SAVE_MS: i64 = 9 * 3_600_000;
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
fn f_w05c_rashid_placement_switches_crystal_anchors_at_server_save() {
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
        let save = day * DAY_MS + SERVER_SAVE_MS;
        for (now, expected) in [(save - 1, before), (save, after)] {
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
