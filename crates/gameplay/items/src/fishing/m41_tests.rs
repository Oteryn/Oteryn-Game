//! The pinned donor's three Night Harpy corpse stages, not a beak possession shortcut.
use super::{GatheringTarget, GatheringYield, gathering_rule};

#[test]
fn m41_stag_beak_skinning_uses_exact_tool_corpse_and_donor_yield() {
    for corpse in [52678, 52679, 52680] {
        assert_eq!(
            gathering_rule(5908, corpse),
            Some((
                GatheringTarget::Corpse { spent_item: 52677 },
                GatheringYield {
                    item: 52632,
                    threshold: 10_000
                },
            )),
            "the pinned donor provides this row; its probability is not an official-stat claim"
        );
        for other_tool in [5942, 3483, 9306] {
            assert!(gathering_rule(other_tool, corpse).is_none());
        }
    }
    assert!(
        gathering_rule(5908, 52677).is_none(),
        "spent corpse cannot yield twice"
    );
}

#[test]
fn water_fishing_qualifies_desert_rod_bait_and_recovery_by_source() {
    use super::{
        DESERT_FISHING_RECOVERY_MS, DESERT_FISHING_SPENT, DESERT_FISHING_WATER, NAIL, SANDFISH,
        WORM, WaterFishing,
    };

    for (rod, target, projected, expected) in [
        (3483, DESERT_FISHING_SPENT, false, WaterFishing::Desert),
        (3483, DESERT_FISHING_SPENT, true, WaterFishing::Spent),
        (
            3483,
            DESERT_FISHING_WATER,
            true,
            WaterFishing::ProjectedDesert,
        ),
        (
            9306,
            DESERT_FISHING_WATER,
            false,
            WaterFishing::MechanicalDesert,
        ),
        (9306, DESERT_FISHING_WATER, true, WaterFishing::Spent),
    ] {
        assert_eq!(
            WaterFishing::classify(rod, target, projected, false),
            Some(expected)
        );
    }
    let projected = WaterFishing::ProjectedDesert;
    assert_eq!(projected.bait(), WORM);
    assert_eq!(WaterFishing::MechanicalSewer.bait(), NAIL);
    assert_eq!(
        projected.catch(DESERT_FISHING_WATER, 1),
        Some(super::GatheringAttempt {
            after: Some(DESERT_FISHING_SPENT),
            yield_item: Some(SANDFISH),
            consumes_bait: true,
        })
    );
    assert_eq!(
        projected.decay(DESERT_FISHING_WATER),
        [(
            u32::from(DESERT_FISHING_WATER),
            i64::from(DESERT_FISHING_RECOVERY_MS)
        )]
    );
}
