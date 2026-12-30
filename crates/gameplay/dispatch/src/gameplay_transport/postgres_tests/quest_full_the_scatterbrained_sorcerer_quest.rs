//! Slice: accept the household circuit, refuse premature reports and exercise
//! the independent lab with prepared ingredients.
use super::classic_quests_fixtures::{talk, talk_expecting};
use super::fixture::Harness;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::world_callbacks::{self, Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

const NAME: &str = "assistant_offer_and_blender_slice";
const NPC: &str = "oteryn:npc.eclesius";

#[test]
fn assistant_offer_and_blender_slice() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let placement =
                super::npc_placement_fixtures::published(NPC)?.ok_or("Eclesius placement")?;
            let mut at: Position = serde_json::from_value(placement["cell"].clone())?;
            at.floor = -at.floor;
            super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario(
                at,
                Some(8),
                false,
                16,
                |owner, admitted, h| Box::pin(opening(owner, admitted, h)),
            )?;

            // The workbench fixture supplies four offerings, verifies refusal, then
            // supplies the fifth and checks consumption, mint and empty re-use twice.
            let station = world_callbacks::embedded_callbacks()?
                .iter()
                .find(|row| {
                    row.quest == "oteryn:quest.the_scatterbrained_sorcerer_quest"
                        && row.key.ends_with("/qready1-scatter-blend")
                })
                .ok_or("scatter blender")?;
            // Fandom, Feed: flour, worm, white mushroom, egg and sling herb.
            let mut ingredients = station
                .offerings
                .iter()
                .map(|input| (input.item.as_str(), input.count))
                .collect::<Vec<_>>();
            ingredients.sort_unstable();
            assert_eq!(
                ingredients,
                [
                    ("oteryn:item.tibia.i3492", 1),
                    ("oteryn:item.tibia.i3603", 1),
                    ("oteryn:item.tibia.i3606", 1),
                    ("oteryn:item.tibia.i3723", 1),
                    ("oteryn:item.tibia.i3738", 1),
                ]
            );
            let reward = station.effects.item_reward.as_ref().ok_or("fish flakes")?;
            assert_eq!(
                (reward.item.as_str(), reward.count),
                ("oteryn:item.tibia.i9109", 1)
            );
            super::quest_world_callbacks_fixtures::scenario(
                "qready1-scatter-blend",
                station.selector.position.ok_or("blender position")?,
                false,
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn opening(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let npc = super::rotten_blood_progression_fixtures::place_npc(
        owner,
        admitted.runtime_actor.ok_or("player")?,
        admitted.game_session_id,
        NPC,
    )
    .await?;
    let before = ledger(h).await?;
    let greeting = talk(owner, admitted, npc, 1, "hi").await?;
    assert_eq!(
        greeting,
        [
            "Hey, you! Due to an... err... unfortunate incident I need a new assistant to do some ridiculously easy and tremendously well paid tasks for me. Are you interested?"
        ]
    );
    assert_eq!(ledger(h).await?, before, "hi");
    assert_eq!(
        talk(owner, admitted, npc, 2, "yes").await?,
        ["Really? Err, I mean, of course! Ask me about your tasks. You can start right away!"]
    );
    let stage: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key = $1")
            .bind("oteryn:quest-progress/scatterbrained/stage")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(stage, 1);
    let accepted = ledger(h).await?;
    assert_eq!(
        accepted,
        (before.0 + 1, before.1 + 1, before.2, before.3, before.4)
    );
    assert_eq!(
        talk(owner, admitted, npc, 3, "task").await?,
        [
            "Sweep three different pieces of furniture with a broom, then come back and tell me about the sweep."
        ]
    );
    assert_eq!(
        talk(owner, admitted, npc, 4, "sweep").await?,
        ["Well, what are you waiting for? Sweep the furniture in the house!"]
    );
    assert_eq!(ledger(h).await?, accepted);
    for (command, word) in [(5, "feed"), (6, "mission"), (7, "mission")] {
        let lines = talk(owner, admitted, npc, command, word).await?;
        assert!(lines.is_empty(), "unexpected {word} response: {lines:?}");
        assert_eq!(ledger(h).await?, accepted, "{word}");
    }
    // No mission was offered at the sweep stage, so there is nothing to confirm.
    let lines = talk_expecting(
        owner,
        admitted,
        npc,
        8,
        "yes",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert!(lines.is_empty(), "unexpected yes response: {lines:?}");
    assert_eq!(ledger(h).await?, accepted, "yes");
    eprintln!("POSTGRES_ECLESIUS assistant accepted once, no premature payout");
    Ok(())
}

async fn ledger(h: &Harness) -> TestResult<(i64, i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_quest_tracks),
        (SELECT count(*) FROM game_character_quest_receipts),
        (SELECT count(*) FROM game_reward_claim_mint_receipts),
        (SELECT count(*) FROM game_character_quest_xp_obligations),
        (SELECT coalesce(sum(total_experience),0)::bigint FROM game_character_progression_state)",
    )
    .fetch_one(&h.pool)
    .await?)
}
