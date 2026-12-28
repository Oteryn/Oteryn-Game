//! Primal Ordeal opening slice. See Primal_Ordeal_Quest/Spoiler, "The Island
//! that time forgot!". There is no recruitment transition to follow yet.
use super::classic_quests_fixtures::install_positions;
use super::npc_placement_fixtures::published;
use super::qengine_rewards_fixtures::talk_outcome;
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::Harness};
use oteryn_gameplay_quests::quest::reward_callbacks::{self, GNOMADNESS_RIPPTOR, RewardCallback};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

const RECRUITER: &str = "oteryn:npc.gnomcruiter";

fn mount_reward() -> TestResult<&'static RewardCallback> {
    reward_callbacks::embedded_callbacks()?
        .iter()
        .find(|row| row.key == GNOMADNESS_RIPPTOR)
        .ok_or_else(|| "Ripptor reward".into())
}

fn scientist_cell() -> TestResult<Position> {
    let placement = published(&mount_reward()?.npc)?.ok_or("Gnomadness placement")?;
    let part = |key: &str| placement["cell"][key].as_i64().ok_or("NPC cell");
    Ok(Position {
        x: part("x")?.try_into()?,
        y: part("y")?.try_into()?,
        floor: (-part("floor")?).try_into()?,
    })
}

#[test]
fn primal_ordeal_recruitment_and_locked_mount() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "primal-ordeal-recruitment";
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            quest_npc_scenario(scientist_cell()?, Some(250), true, 16, |owner, a, h| {
                Box::pin(opening(owner, a, h))
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn opening(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    // The World lacks Gnomcruiter. Give his published dialogue a nearby
    // fixture contact to probe the next blocker even with that gap removed.
    assert!(published(RECRUITER)?.is_none());
    let reward = mount_reward()?;
    let at = scientist_cell()?;
    let [recruiter, scientist] = install_positions(
        owner,
        a,
        [RECRUITER, &reward.npc],
        [Position { x: at.x + 1, ..at }, at],
    )
    .await?;
    let greeting = talk_outcome(owner, a, recruiter, 100, "hi").await?;
    assert_eq!(greeting.disposition, NpcIntentDisposition::Ok);
    assert_eq!(
        greeting.conversation.ok_or("recruiter greeting")?.lines,
        ["Oh, hello. You might be one of the talented adventurers we are looking for!"]
    );
    for (id, word) in [(101, "talented"), (102, "yes"), (103, "join")] {
        let reply = talk_outcome(owner, a, recruiter, id, word).await?;
        // Unrecognised words in an open conversation are acknowledged silently.
        assert_eq!(reply.disposition, NpcIntentDisposition::Ok, "{word}");
        assert!(reply.conversation.is_none(), "{word}");
    }
    assert_eq!(
        talk_outcome(owner, a, recruiter, 104, "bye")
            .await?
            .disposition,
        NpcIntentDisposition::Ok
    );

    // Out-of-order reward probe only. No travel or hazard progress is assumed.
    assert_eq!(
        talk_outcome(owner, a, scientist, 105, "hi")
            .await?
            .disposition,
        NpcIntentDisposition::Ok
    );
    let [keyword] = reward.keywords.as_slice() else {
        return Err("mount keyword".into());
    };
    for id in [106, 107] {
        let refused = talk_outcome(owner, a, scientist, id, keyword).await?;
        assert_eq!(refused.disposition, NpcIntentDisposition::Rejected);
        assert_eq!(
            refused.conversation.ok_or("locked mount reply")?.lines,
            reward.failure_reply
        );
        let counts: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1),
                    (SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key=$2),
                    (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$3)")
            .bind(&reward.quest)
            .bind(reward_callbacks::mount_grant_key(reward.mount.as_deref().ok_or("mount")?))
            .bind(reward.achievement.as_deref().ok_or("achievement")?)
            .fetch_one(&h.pool).await?;
        assert_eq!(counts, (0, 0, 0));
    }
    eprintln!("POSTGRES_ASSERTED recruitment blocked, no quest receipt, mount or achievement");
    Ok(())
}
