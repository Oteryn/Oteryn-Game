use super::TestResult;
use super::chest_quest_journey_fixtures::{self, Hunt, Objective, Route, cell};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{North, South};

#[test]
fn wedding_ring_quest_full_journey() -> TestResult {
    chest_quest_journey_fixtures::run(Route {
        name: "wedding_ring_quest_full_journey",
        quest: "oteryn:quest.wedding_ring_quest",
        claims: &[
            "oteryn:reward-claim.kv.weddingring1",
            "oteryn:reward-claim.kv.weddingring2",
        ],
        missions: &[
            "Enter the Hero Cave chamber",
            "Defeat the three Heroes",
            "Claim the Dragon Necklace",
            "Claim the Wedding Ring",
        ],
        start: cell(33155, 31618, -15),
        minimum: cell(33153, 31618, -15),
        maximum: cell(33158, 31625, -15),
        entry: South,
        retreat: North,
        objective: Objective::Hunt(Hunt {
            descent: None,
            defenders: const {
                &[
                    (cell(33154, 31619, -15), "oteryn:creature.hero"),
                    (cell(33155, 31623, -15), "oteryn:creature.hero"),
                    (cell(33157, 31623, -15), "oteryn:creature.hero"),
                ]
            },
            objective_track: "oteryn:quest-progress/chosen-source/wedding_ring_quest/s2",
            chest_approach: cell(33157, 31621, -15),
        }),
    })
}
