use super::TestResult;
use super::chest_quest_journey_fixtures::{self, Hunt, Objective, Route, cell};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, West};

#[test]
fn frost_dragon_quest_full_journey() -> TestResult {
    chest_quest_journey_fixtures::run(Route {
        name: "frost_dragon_quest_full_journey",
        quest: "oteryn:quest.frost_dragon_quest",
        claims: &["oteryn:reward-claim.quest.u8_0.shardsof_ancient_winters.okolnir"],
        missions: &[
            "Enter the Okolnir lair",
            "Defeat a Frost Dragon",
            "Recover the Okolnir cache",
            "Complete the Frost Dragon Quest",
        ],
        start: cell(32147, 31431, -8),
        minimum: cell(32144, 31428, -8),
        maximum: cell(32153, 31439, -8),
        entry: West,
        retreat: East,
        objective: Objective::Hunt(Hunt {
            descent: None,
            defenders: const { &[(cell(32147, 31436, -8), "oteryn:creature.frost_dragon")] },
            objective_track: "oteryn:quest-progress/chosen-source/frost_dragon_quest/s2",
            chest_approach: cell(32146, 31431, -8),
        }),
    })
}
