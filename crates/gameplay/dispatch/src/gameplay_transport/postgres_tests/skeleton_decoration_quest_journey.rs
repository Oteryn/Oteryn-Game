use super::TestResult;
use super::chest_quest_journey_fixtures::{self, Route, cell};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{North, South};

#[test]
fn skeleton_decoration_quest_full_journey() -> TestResult {
    chest_quest_journey_fixtures::run(Route {
        name: "skeleton_decoration_quest_full_journey",
        quest: "oteryn:quest.skeleton_decoration_quest",
        claim: "oteryn:reward-claim.quest.u8_0.shardsof_ancient_winters.tyrsung",
        start: cell(32431, 31238, -8),
        minimum: cell(32430, 31235, -8),
        maximum: cell(32431, 31238, -8),
        entry: North,
        retreat: South,
        approach: North,
    })
}
