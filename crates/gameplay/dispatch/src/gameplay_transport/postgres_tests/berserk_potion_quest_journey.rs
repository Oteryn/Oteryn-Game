use super::TestResult;
use super::chest_quest_journey_fixtures::{self, Hunt, Objective, Route, cell};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, West};

#[test]
fn berserk_potion_quest_full_journey() -> TestResult {
    chest_quest_journey_fixtures::run(Route {
        name: "berserk_potion_quest_full_journey",
        quest: "oteryn:quest.berserk_potion_quest",
        claims: &["oteryn:reward-claim.quest.u8_0.shardsof_ancient_winters.helheim"],
        missions: &[
            "Enter the Helheim cave",
            "Clear the northern bone chamber",
            "Search the pile of bones",
        ],
        start: cell(32480, 31179, -7),
        minimum: cell(32473, 31146, -10),
        maximum: cell(32503, 31194, -7),
        entry: West,
        retreat: East,
        objective: Objective::Hunt(Hunt {
            // Walk down the three captured cave transitions from the Helheim entry.
            descent: Some(cell(32498, 31186, -10)),
            defenders: const {
                &[
                    (cell(32497, 31184, -10), "oteryn:creature.bonebeast"),
                    (cell(32502, 31183, -10), "oteryn:creature.demon_skeleton"),
                    (cell(32501, 31187, -10), "oteryn:creature.bonebeast"),
                    (cell(32498, 31189, -10), "oteryn:creature.demon_skeleton"),
                ]
            },
            objective_track: "oteryn:quest-progress/chosen-source/berserk_potion_quest/s2",
            chest_approach: cell(32490, 31193, -10),
        }),
    })
}
