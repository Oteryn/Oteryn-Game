use super::TestResult;
use super::chest_quest_journey_fixtures::{self, Objective, Route, cell};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{North, South};

#[test]
fn skeleton_decoration_quest_full_journey() -> TestResult {
    chest_quest_journey_fixtures::run(Route {
        name: "skeleton_decoration_quest_full_journey",
        quest: "oteryn:quest.skeleton_decoration_quest",
        claims: &["oteryn:reward-claim.quest.u8_0.shardsof_ancient_winters.tyrsung"],
        missions: &[
            "Enter the Tyrsung chamber",
            "Find the treasure chest",
            "Claim the Skeleton Decoration",
        ],
        start: cell(32431, 31238, -8),
        minimum: cell(32430, 31235, -8),
        maximum: cell(32431, 31238, -8),
        entry: North,
        retreat: South,
        objective: Objective::Step(North),
    })
}
