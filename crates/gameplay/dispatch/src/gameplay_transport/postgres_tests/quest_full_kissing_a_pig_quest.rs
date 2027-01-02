//! Free account at the authored level, beside the published Pig. No quest state is seeded.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quests_fixtures::{install_positions, talk, talk_expecting},
    fixture::Harness,
    quest_world_callbacks_fixtures::scenario::quest_npc_scenario,
};
use oteryn_gameplay_quests::quest::{
    authored_bindings::Bindings,
    reward_callbacks::{self, ActorConditionRequirement},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

fn bindings() -> TestResult<Bindings> {
    Ok(Bindings::parse(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/authored-bindings/kissing_a_pig_journey.json"
    )))?)
}

fn placement(npc: &str) -> TestResult<Position> {
    let shard: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00500-00999.json"
    )))?;
    let row = shard["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["npc"] == npc)
        .ok_or("Pig placement")?;
    let mut cell: Position = serde_json::from_value(row["cell"].clone())?;
    cell.floor = -cell.floor;
    Ok(cell)
}

#[test]
fn pig_requires_banshees_completion_before_the_first_lesson() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let start = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "kissing-a-pig",
        256 << 20,
        || {
            let data = bindings()?;
            let quest = data.quests.first().ok_or("quest")?;
            let gate = quest.admission.as_ref().ok_or("admission")?;
            assert!(!gate.premium);
            let pig = data.reward_callbacks().next().ok_or("Pig")?;
            let mut beside = placement(&pig.npc)?;
            beside.x -= 1;
            quest_npc_scenario(
                beside,
                Some(gate.minimum_level),
                false,
                16,
                |owner, player, h| Box::pin(exercise(owner, player, h)),
            )
        },
    )?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED kissing-a-pig duration={:?}",
        start.elapsed()
    );
    Ok(())
}

async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let data = bindings()?;
    let quest = data.quests.first().ok_or("quest")?;
    let pig = data.reward_callbacks().next().ok_or("Pig")?;
    let catalogue = owner.quest_catalogue.as_ref().ok_or("catalogue")?;
    assert_eq!(
        catalogue
            .transition(&pig.key)
            .ok_or("kiss transition")?
            .quest,
        quest.quest
    );
    let [required] = quest
        .admission
        .as_ref()
        .ok_or("admission")?
        .prerequisites
        .as_slice()
    else {
        return Err("expected one prerequisite".into());
    };
    assert!(catalogue.definition_hash(&required.quest).is_some());
    let completed: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_quest_states WHERE quest_key=$1 AND completed_character_revision IS NOT NULL)"
    ).bind(&required.quest).fetch_one(&h.pool).await?;
    assert!(!completed);
    // Check the loaded dialogue fixes separately from what this character can reach.
    let offers = reward_callbacks::offered_rows(catalogue)?;
    // Optional visits follow the number of lessons learned, even mid-mission.
    for (lesson, range) in [5..=10, 11..=11, 12..=14, 15..=19, 20..=20, 21..=21]
        .into_iter()
        .enumerate()
    {
        for story in range {
            let mut topic = 0;
            for word in ["kiss", "yes"] {
                let mut choices = offers.iter().filter(|row| {
                    row.npc == pig.npc
                        && row.topic == topic
                        && row.matches_keyword(word)
                        && row
                            .storage
                            .iter()
                            .all(|gate| (gate.minimum..=gate.maximum).contains(&story))
                });
                let choice = choices.next().ok_or("missing optional Pig reply")?;
                assert!(choices.next().is_none(), "ambiguous {word} at {story}");
                assert!(choice.storage.iter().all(|gate| gate.preserve));
                if word == "yes" {
                    assert!(
                        choice
                            .key
                            .ends_with(&format!("/pig-kiss-progress-{}", lesson + 1))
                    );
                }
                topic = choice.next_topic;
            }
            assert_eq!(topic, 0);
        }
    }
    for source in data
        .reward_callbacks()
        .filter(|row| row.carried_item.is_none())
    {
        let row = offers
            .iter()
            .find(|row| row.key == source.key)
            .ok_or_else(|| format!("missing offer {}", source.key))?;
        // The question rows only change the topic; the kiss itself needs a drunk character.
        if row.key.ends_with("/tim-kiss-male") || row.key.ends_with("/tim-kiss-female") {
            assert_eq!(
                row.requires_actor_conditions,
                [ActorConditionRequirement::Drunk]
            );
        }
        if row.key.ends_with("/pig-final-yes") {
            let [cue] = row.magic_effects.as_slice() else {
                return Err("final kiss effect".into());
            };
            assert_eq!(cue.effect, "CONST_ME_HEARTS");
            assert!(cue.effect_id().is_some());
            assert_eq!(row.reply, source.reply);
        }
    }
    let [npc] = install_positions(owner, player, [&pig.npc], [placement(&pig.npc)?]).await?;
    talk(owner, player, npc, 1, "hi").await?;
    talk_expecting(
        owner,
        player,
        npc,
        2,
        "kiss",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_quest_tracks WHERE quest_key=$1),
        (SELECT count(*) FROM game_character_quest_states WHERE quest_key=$1),
        (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$2)",
    )
    .bind(&quest.quest)
    .bind(&pig.key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(counts, (0, 0, 0));
    Ok(())
}
