//! The lever refuses a partial counter even if the other three areas are full.
use super::TestResult;
use super::srx3_rotten_advanced_fixtures::{Extra, scenario_with_step};
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::foundation::MovementLocalPosition;

#[test]
fn ichgahal_refuses_partial_charges_without_spending() -> TestResult {
    // Crystal rotten_ichgahal.lua:8, first waiting pad.
    scenario_with_step(
        PinnedActivitySourceRoom::Ichgahal,
        MovementLocalPosition {
            x: 32978,
            y: 32333,
            floor: 15,
        },
        "oteryn:creature.ichgahal",
        false,
        false,
        Extra::PartialCharges,
    )
}
