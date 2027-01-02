//! Premium player with the two NPCs staged together. Only the two coins are supplied.
//! The durable writer reads PostgreSQL transaction time, so expiry is previewed only.
use super::classic_quests_fixtures::{install, talk};
use super::fixture::{Harness, debug, id};
use super::m39_bone_journey_fixtures::{carried, stage};
use super::qengine_rewards_fixtures::talk_outcome;
use super::quest_world_callbacks_fixtures::{input_item, scenario::quest_npc_scenario};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::quest_state::npc_program::{self, NpcEligibility, NpcProgramRequest};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_quests::quest::npc_rules::{NpcRuleDocument, NpcRuleTrigger};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use serde_json::Value;
use std::time::Instant;

const NAME: &str = "sea_of_light_plans_and_study";
const ROOT: &str = "oteryn:quest-progress/quest/u8_54/sea_of_light/";

fn start(npc: &str) -> TestResult<Position> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let index: Value = serde_json::from_slice(&std::fs::read(
        root.join("content/world/npc-placements/index.json"),
    )?)?;
    for shard in index["shards"].as_array().ok_or("NPC shards")? {
        let data: Value =
            serde_json::from_slice(&std::fs::read(root.join(shard.as_str().ok_or("shard")?))?)?;
        for row in data["records"].as_array().ok_or("NPC placements")? {
            let placement = &row["declaration"];
            if placement["npc"] == npc {
                let mut at: Position = serde_json::from_value(placement["cell"].clone())?;
                at.floor = -at.floor;
                return Ok(at);
            }
        }
    }
    Err("missing Spectulus placement".into())
}

fn rules() -> TestResult<NpcRuleDocument> {
    Ok(serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/dialogues/quest-rules-supplemental/sea-of-light.json"
    )))?)
}

fn speaker<'a>(data: &'a NpcRuleDocument, suffix: &str) -> TestResult<&'a str> {
    data.rules
        .iter()
        .find(|rule| rule.key.ends_with(suffix))
        .map(|rule| rule.npc.as_str())
        .ok_or_else(|| "missing speaker".into())
}

#[test]
fn sea_of_light_plans_and_study() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let began = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let at = start(speaker(&rules()?, "/offer")?)?;
            quest_npc_scenario(at, None, true, 16, |owner, player, h| {
                Box::pin(play(owner, player, h))
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        began.elapsed(),
        result.is_ok()
    );
    result
}

async fn xp(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn plans(h: &Harness, expected: i64) -> TestResult {
    for key in ["questline", "mission1"] {
        assert_eq!(
            stage(h, &format!("{ROOT}{key}")).await?,
            Some(expected),
            "{key}"
        );
    }
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let data = rules()?;
    let npc = speaker(&data, "/offer")?;
    let [spectulus, beggar] = install(owner, player, [npc, speaker(&data, "/give-plans")?]).await?;
    let initial = xp(h).await?;
    assert_eq!(stage(h, &format!("{ROOT}questline")).await?, None);
    talk(owner, player, spectulus, 3000, "hi").await?;
    talk(owner, player, spectulus, 3001, "mission").await?;
    talk(owner, player, spectulus, 3002, "yes").await?;
    plans(h, 1).await?;
    assert_eq!(xp(h).await?, initial + 100);
    talk(owner, player, spectulus, 3003, "bye").await?;
    talk(owner, player, beggar, 3004, "hi").await?;
    let clue = talk(owner, player, beggar, 3005, "device").await?;
    assert!(clue.iter().any(|s| s.contains("scientist")));
    talk(owner, player, beggar, 3006, "scientist").await?;
    let refused = talk(owner, player, beggar, 3007, "yes").await?;
    assert!(
        refused.iter().any(|s| s.contains("two gold coins")),
        "{refused:?}"
    );
    plans(h, 1).await?;
    assert_eq!(carried(h, 9696).await?, 0);
    let fence = owner
        .current_quest_fence(player.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: start(npc)?,
            item: "oteryn:item.tibia.i3031".into(),
            count: 2,
        },
        600,
        true,
    )
    .await?;
    // Crystal shoddy_beggar.lua:98-103 cancels an unpaid offer.
    talk_outcome(owner, player, beggar, 3008, "yes").await?;
    plans(h, 1).await?;
    assert_eq!(carried(h, 3031).await?, 2);
    talk(owner, player, beggar, 3009, "scientist").await?;
    talk(owner, player, beggar, 3010, "yes").await?;
    plans(h, 2).await?;
    assert_eq!(carried(h, 3031).await?, 0);
    assert_eq!(carried(h, 9696).await?, 1);
    talk(owner, player, beggar, 3011, "bye").await?;
    talk(owner, player, spectulus, 3012, "hi").await?;
    owner
        .refresh_quest_session(player.game_session_id, false)
        .await;
    let now = || {
        sqlx::query_scalar::<_, i64>("SELECT floor(extract(epoch FROM now()))::bigint")
            .fetch_one(&h.pool)
    };
    let before = now().await?;
    talk(owner, player, spectulus, 3013, "mission").await?;
    let after = now().await?;
    plans(h, 3).await?;
    assert_eq!(carried(h, 9696).await?, 0);
    assert_eq!(xp(h).await?, initial + 500);
    let timer = format!("{ROOT}study_timer");
    let deadline = stage(h, &timer).await?.ok_or("study timer")?;
    assert!((before + 1800..=after + 1800).contains(&deadline));
    owner
        .refresh_quest_session(player.game_session_id, false)
        .await;
    let replay = talk(owner, player, spectulus, 3014, "mission").await?;
    assert!(replay.iter().any(|s| s.contains("still working")));
    plans(h, 3).await?;
    assert_eq!(xp(h).await?, initial + 500);
    assert_eq!(stage(h, &timer).await?, Some(deadline));
    assert_eq!(stage(h, &format!("{ROOT}mission2")).await?, None);

    // Read the committed tracks unchanged. Equality must still refuse the next mission.
    let tracks = sqlx::query_as::<_, (String, i64)>(
        "SELECT track_key, value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND starts_with(track_key, $2)",
    )
    .bind(id(41).as_slice())
    .bind(ROOT)
    .fetch_all(&h.pool)
    .await?
    .into_iter()
    .collect();
    let catalogue = super::quest_container_chests_fixtures::embedded_catalogue()?;
    let mut topic = 0;
    for (time, message, next) in [
        (deadline, "mission", 0),
        (deadline + 1, "mission", 2),
        (deadline + 1, "yes", 3),
        (deadline + 1, "yes", 4),
        (deadline + 1, "yes", 0),
    ] {
        let plan = npc_program::preview(
            &NpcProgramRequest {
                command: CommandRef::new(
                    player.game_session_id,
                    CommandId::new(3015).map_err(debug)?,
                ),
                npc: npc.into(),
                trigger: NpcRuleTrigger::Say,
                message: message.into(),
                topic,
                transition_key: String::new(),
            },
            &tracks,
            &catalogue,
            time,
            &NpcEligibility {
                premium_current: true,
                ..Default::default()
            },
        )
        .map_err(debug)?
        .ok_or("study preview")?;
        assert_eq!(plan.quest, data.quest);
        assert_eq!(plan.next_topic, next);
        topic = next;
        if time > deadline && next == 0 {
            for (key, value) in [("questline", 4), ("mission1", 4), ("mission2", 1)] {
                let track = format!("{ROOT}{key}");
                assert!(
                    plan.track_changes
                        .iter()
                        .any(|change| change.key == track && change.after == value),
                    "{key}"
                );
            }
        } else {
            assert!(plan.track_changes.is_empty());
        }
    }
    eprintln!("POSTGRES_EXECUTED {NAME} plans consumed, 500 XP, timer and replay verified");
    Ok(())
}
