//! Premium, Ferumbras completion and externally acquired tokens are prepared.
//! The three Rift rewards all go through Cledwyn's real talk commands.
use super::{
    TestResult,
    fixture::{Harness, debug},
    qengine_rewards_fixtures::{wire_conversation, wire_reward},
    qengine_voucher_stories_fixtures::{mask, mint, quantity},
    quest_world_callbacks_fixtures::scenario::quest_npc_scenario,
};
use oteryn_gameplay_quests::quest::{QuestTransition, reward_callbacks, world_callbacks::Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::{Ok as Granted, Rejected};
use std::time::Instant;

const NAME: &str = "rift_warrior_outfits_full_journey";
const QUEST: &str = "oteryn:quest.rift_warrior_outfits_quest";

#[test]
fn rift_warrior_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, journey);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn rewards(h: &Harness, grants: i64, earned: bool) -> TestResult {
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_appearance_unlocks")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(count, grants);
    let achievements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind("oteryn:achievement/rift_warrior")
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(achievements, i64::from(earned));
    let completions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        completions,
        i64::from(earned),
        "only the second addon completes Rift Warrior"
    );
    Ok(())
}

fn journey() -> TestResult {
    let callbacks = reward_callbacks::load()?;
    let base = callbacks
        .iter()
        .find(|c| c.quest == QUEST && c.take.is_empty())
        .ok_or("base")?;
    let placement =
        super::npc_placement_fixtures::published(&base.npc)?.ok_or("Cledwyn placement")?;
    let cell: Position = serde_json::from_value(placement["cell"].clone())?;
    // The NPC installer puts Cledwyn one tile south of the player.
    let start = Position {
        x: cell.x,
        y: cell.y - 1,
        floor: -cell.floor,
    };
    quest_npc_scenario(start, None, true, 16, |owner, admitted, h| {
        Box::pin(async move {
            let callbacks = reward_callbacks::load()?;
            let stage = |keyword: &str| {
                callbacks
                    .iter()
                    .find(|c| c.quest == QUEST && c.keywords.iter().any(|k| k == keyword))
                    .ok_or("missing Rift reward")
            };
            let base = stage("rift warrior outfit")?;
            let first = stage("first")?;
            let second = stage("second")?;
            let outfit = &base.outfit.as_ref().ok_or("base outfit")?.outfit;
            assert_eq!(outfit, "oteryn:outfit.rift_warrior");
            let [cost] = first.take.as_slice() else {
                return Err("first token cost".into());
            };
            assert_eq!(second.take, first.take);
            // Fandom Rift Warrior Outfits Quest/Spoiler, both addon hand-ins.
            assert_eq!(
                (cost.item.as_str(), cost.count),
                ("oteryn:item.tibia.i22516", 100)
            );
            let token = cost
                .item
                .strip_prefix("oteryn:item.tibia.i")
                .ok_or("token")?
                .parse()?;
            let [parent] = base.requires_completed_quests.as_slice() else {
                return Err("parent quest".into());
            };
            assert_eq!(parent, "oteryn:quest.ferumbras_ascension_quest");
            let key = "oteryn:quest-transition/qengine2-story/l13-ferumbras-complete";
            let catalogue = owner.quest_catalogue.as_ref().ok_or("catalogue")?;
            owner.quest_catalogue = Some(
                catalogue
                    .with_fixture_transition(QuestTransition {
                        key: key.into(),
                        quest: parent.clone(),
                        effects: vec![],
                        completes: true,
                        experience: None,
                        world_change: None,
                    })
                    .map_err(debug)?
                    .into(),
            );
            super::qd_world_fixtures::select_talk_capabilities(
                owner,
                admitted,
                &[3, 4, 6, 11, 15, 18, 25],
            )?;
            let [npc] =
                super::classic_quests_fixtures::install(owner, admitted, [&base.npc]).await?;
            assert_eq!(
                wire_reward(owner, admitted, npc, base, false).await?.0,
                Rejected
            );
            rewards(h, 0, false).await?;
            super::qengine_outfit_stories_fixtures::commit_fixture(owner, admitted, key, 9800)
                .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            assert_eq!(
                wire_reward(owner, admitted, npc, base, true).await?.0,
                Granted
            );
            mask(owner, admitted, outfit, 0).await?;
            rewards(h, 1, false).await?;

            let mut ordinal = 99000;
            let price = i64::from(cost.count);
            mint(owner, admitted, token, cost.count, &mut ordinal).await?;
            assert_eq!(
                wire_reward(owner, admitted, npc, second, false).await?.0,
                Rejected
            );
            assert_eq!(quantity(h, token).await?, price);
            mask(owner, admitted, outfit, 0).await?;
            assert_eq!(
                wire_conversation(
                    owner,
                    admitted,
                    npc,
                    first,
                    true,
                    vec!["hi", "silver", "addons", "first"]
                )
                .await?
                .0,
                Granted
            );
            assert_eq!(quantity(h, token).await?, 0);
            mask(owner, admitted, outfit, 1).await?;
            rewards(h, 2, false).await?;

            mint(owner, admitted, token, cost.count, &mut ordinal).await?;
            assert_eq!(
                wire_conversation(
                    owner,
                    admitted,
                    npc,
                    second,
                    true,
                    vec!["hi", "silver", "addons", "second"]
                )
                .await?
                .0,
                Granted
            );
            assert_eq!(quantity(h, token).await?, 0);
            mask(owner, admitted, outfit, 3).await?;
            rewards(h, 3, true).await?;

            // New command, enough tokens: refusal must not depend on an empty purse.
            mint(owner, admitted, token, cost.count, &mut ordinal).await?;
            assert_eq!(
                wire_reward(owner, admitted, npc, second, false).await?.0,
                Rejected
            );
            assert_eq!(quantity(h, token).await?, price);
            mask(owner, admitted, outfit, 3).await?;
            rewards(h, 3, true).await
        })
    })
}
