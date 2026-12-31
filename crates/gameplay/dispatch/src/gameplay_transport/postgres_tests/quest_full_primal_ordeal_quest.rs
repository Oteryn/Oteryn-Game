//! Primal Ordeal through the Fairy Trails assignment and the premature mount refusal.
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

// Gnominer has a second, adjacent BR contact on the same floor.
fn verify_fandom_placement(npc: &str) -> TestResult {
    use serde_json::Value;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let index: Value = serde_json::from_slice(&std::fs::read(
        root.join("content/world/npc-placements/index.json"),
    )?)?;
    let mut matches = 0;
    for shard in index["shards"].as_array().ok_or("placement shards")? {
        let path = root.join(shard.as_str().ok_or("placement path")?);
        let document: Value = serde_json::from_slice(&std::fs::read(path)?)?;
        for record in document["records"].as_array().ok_or("placement records")? {
            let row = &record["declaration"];
            if row["npc"] == npc
                && row["provenance"]
                    .as_array()
                    .ok_or("NPC sources")?
                    .iter()
                    .any(|source| source["repository"] == "tibia.fandom.com")
            {
                matches += 1;
            }
        }
    }
    assert_eq!(matches, 1, "{npc} Fandom contact");
    Ok(())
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
    // Place the three published speakers in conversation range for this dialogue slice.
    let miner = "oteryn:npc.gnominer";
    assert!(published(RECRUITER)?.is_some());
    verify_fandom_placement(miner)?;
    let reward = mount_reward()?;
    let at = scientist_cell()?;
    let [recruiter, foreman, scientist] = install_positions(
        owner,
        a,
        [RECRUITER, miner, &reward.npc],
        [
            Position { x: at.x + 1, ..at },
            // The player starts immediately west of Gnomadness.
            Position { y: at.y + 1, ..at },
            at,
        ],
    )
    .await?;
    let greeting = talk_outcome(owner, a, recruiter, 100, "hi").await?;
    assert_eq!(greeting.disposition, NpcIntentDisposition::Ok);
    assert_eq!(
        greeting.conversation.ok_or("recruiter greeting")?.lines,
        ["Oh, hello. You might be one of the talented adventurers we are looking for!"]
    );
    for (id, npc, word, expected) in [
        (101, recruiter, "talented", "gnomish expedition corps"),
        (102, recruiter, "yes", "exaltation forge"),
        (103, recruiter, "join", "Cormaya"),
        (104, recruiter, "bye", "Take care"),
        (105, foreman, "hi", "operation challenger"),
        (106, foreman, "challenger", "seven of them"),
    ] {
        let reply = talk_outcome(owner, a, npc, id, word).await?;
        assert_eq!(reply.disposition, NpcIntentDisposition::Ok, "{word}");
        assert!(
            reply
                .conversation
                .ok_or("missing quest response")?
                .lines
                .iter()
                .any(|line| line.contains(expected)),
            "{word}"
        );
        if word == "join" || word == "challenger" {
            let stage: i64 = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks
                 WHERE track_key=$1 AND character_id=encode($2,'hex')::uuid",
            )
            .bind("oteryn:quest-progress/primal-ordeal/stage")
            .bind(super::fixture::id(41).as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(stage, if word == "join" { 1 } else { 2 });
        }
    }
    assert_eq!(
        talk_outcome(owner, a, foreman, 107, "bye")
            .await?
            .disposition,
        NpcIntentDisposition::Ok
    );
    // Out-of-order reward probe only. No travel or hazard progress is assumed.
    assert_eq!(
        talk_outcome(owner, a, scientist, 108, "hi")
            .await?
            .disposition,
        NpcIntentDisposition::Ok
    );
    let [keyword] = reward.keywords.as_slice() else {
        return Err("mount keyword".into());
    };
    for id in [109, 110] {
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
        assert_eq!(counts, (2, 0, 0));
    }
    eprintln!("POSTGRES_ASSERTED recruited, Fairy Trails assigned, no mount or achievement");
    Ok(())
}
