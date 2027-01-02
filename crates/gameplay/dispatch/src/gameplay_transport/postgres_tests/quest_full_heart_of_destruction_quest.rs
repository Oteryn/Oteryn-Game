//! Fandom Heart of Destruction Quest/Spoiler, through acceptance at Svargrond.
//! The rotating breach and its ten local kills are outside this slice.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quests_fixtures::install_positions, fixture::Harness,
    npc_placement_fixtures::published_on, qengine_rewards_fixtures::talk_outcome,
    quest_world_callbacks_fixtures::scenario::quest_npc_scenario,
};
use oteryn_gameplay_quests::quest::{
    reward_callbacks::{self, RewardCallback},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

fn acceptance() -> TestResult<RewardCallback> {
    reward_callbacks::load()?
        .into_iter()
        .find(|row| row.key.ends_with("/heart-of-destruction/accept"))
        .ok_or_else(|| "Messenger acceptance".into())
}

fn messenger(row: &RewardCallback) -> TestResult<Position> {
    let place = published_on(&row.npc, Some(6))?.ok_or("Svargrond Messenger")?;
    let part = |key: &str| place["cell"][key].as_i64().ok_or("NPC coordinate");
    Ok(Position {
        x: u16::try_from(part("x")?)?,
        y: u16::try_from(part("y")?)?,
        floor: i8::try_from(-part("floor")?)?,
    })
}

#[test]
fn messenger_acceptance_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "heart-of-destruction";
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            let mut at = messenger(&acceptance()?)?;
            at.y -= 1;
            // Prepare only level, Premium and a staging tile next to the published NPC.
            quest_npc_scenario(at, Some(150), true, 16, |owner, a, h| {
                Box::pin(play(owner, a, h))
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::qd_world_fixtures::select_talk_capabilities(owner, a, &[3, 4, 6, 11, 15, 18, 25])?;
    let row = acceptance()?;
    let reward = reward_callbacks::load()?
        .into_iter()
        .find(|c| c.quest == row.quest && c.completes)
        .ok_or("Yana reward")?;
    let at = messenger(&row)?;
    // Bring Yana into reach only to check an early reward request.
    let [npc, yana] = install_positions(
        owner,
        a,
        [&row.npc, &reward.npc],
        [at, Position { x: at.x + 1, ..at }],
    )
    .await?;
    let check = async |accepted: i64| -> TestResult {
        let state: (i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT
            COALESCE((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),0),
            (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$3),
            (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$4),
            (SELECT count(*) FROM game_character_quest_states WHERE quest_key=$2 AND completed_character_revision IS NOT NULL),
            (SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/ender_of_the_end')",
        )
        .bind(&row.storage[0].track)
        .bind(&row.quest)
        .bind(&row.key)
        .bind(&reward.key)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(state, (accepted, accepted, 0, 0, 0));
        Ok(())
    };
    check(0).await?;
    let unfocused = talk_outcome(owner, a, npc, 100, "yes").await?;
    assert_eq!(unfocused.disposition, NpcIntentDisposition::NoConversation);
    check(0).await?;
    let hi = talk_outcome(owner, a, npc, 101, "hi").await?;
    assert_eq!(
        hi.conversation.ok_or("greeting")?.lines,
        ["Greetings! It's good to see you {alive}."]
    );
    let early = talk_outcome(owner, a, npc, 102, "yes").await?;
    // Ordinary chat accepts unrecognised text at topic zero. No quest reply or receipt.
    assert_eq!(early.disposition, NpcIntentDisposition::Ok);
    assert!(early.conversation.is_none() && !early.inventory_changed);
    check(0).await?;
    let offer = talk_outcome(owner, a, npc, 103, "strong").await?;
    assert_eq!(
        offer.conversation.ok_or("offer")?.lines,
        [
            "Only the strong can hope to overcome the Heart of Destruction itself. Are you willing to take this task upon you?"
        ]
    );
    check(0).await?;
    let yes = talk_outcome(owner, a, npc, 104, "yes").await?;
    assert_eq!(yes.disposition, NpcIntentDisposition::Ok);
    assert_eq!(yes.conversation.ok_or("acceptance")?.lines, row.reply);
    check(1).await?;
    let replay = talk_outcome(owner, a, npc, 105, "yes").await?;
    assert!(replay.conversation.is_none() && !replay.inventory_changed);
    check(1).await?;
    talk_outcome(owner, a, npc, 106, "bye").await?;
    let closed = talk_outcome(owner, a, npc, 107, "yes").await?;
    assert_eq!(closed.disposition, NpcIntentDisposition::NoConversation);
    check(1).await?;
    talk_outcome(owner, a, yana, 108, "hi").await?;
    let premature = talk_outcome(owner, a, yana, 109, "worth").await?;
    assert_eq!(
        premature.conversation.ok_or("Yana requirement")?.lines,
        [
            "Disrupt the Heart of Destruction, fell the World Devourer to prove your worth and you will be granted the power to imbue 'Powerful Strike', 'Powerful Void' and 'Powerful Vampirism'."
        ]
    );
    check(1).await?;
    eprintln!("POSTGRES Messenger accepted once, no premature completion or achievement");
    Ok(())
}
