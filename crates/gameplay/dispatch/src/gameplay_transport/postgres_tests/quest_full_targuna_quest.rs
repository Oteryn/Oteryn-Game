//! Crystal 201189f8 movements_main_continent_hint.lua and lizzie.lua.
//! Slice ends when Lizzie, Sterling and Emiliana have given their missions.
//! No quest progress is seeded.
use super::TestResult;
use super::classic_quests_fixtures::{install, talk};
use super::fixture::{Harness, id};
use super::qengine_rewards_fixtures::talk_outcome;
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::{
    loader, reward_callbacks,
    targuna_ram::QUEST,
    world_callbacks::{self, Callback},
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use std::time::Instant;

// The map hand-in is unreachable from a fresh character. Check only its
// published reward terms here, without manufacturing Morla's completion.
fn check_sterling_reward() -> TestResult {
    let state = loader::load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
    let marker = reward_callbacks::resolved_callbacks(state.catalogue())?
        .iter()
        .find(|c| c.quest == QUEST && c.npc == "oteryn:npc.sterling" && c.map_mark.is_some())
        .ok_or("Sterling treasure mark")?;
    let transition = state
        .catalogue()
        .transition(&marker.key)
        .ok_or("Sterling transition")?;
    // Tibia Fandom, Targuna Quest/Spoiler, A long lost treasure.
    assert_eq!(transition.experience, Some(3_000));
    Ok(())
}

fn arrival() -> TestResult<Callback> {
    world_callbacks::load()?
        .into_iter()
        .find(|c| c.quest == QUEST && !c.selector.position_aliases.is_empty())
        .ok_or_else(|| "Targuna ferry arrival".into())
}

async fn assert_arrival(h: &Harness, callback: &Callback) -> TestResult {
    let mut expected = callback
        .storage
        .iter()
        .map(|s| (s.track.clone(), s.set))
        .collect::<Vec<_>>();
    expected.sort();
    let tracks: Vec<(String, i64)> = sqlx::query_as(
        "SELECT track_key,value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 ORDER BY track_key COLLATE \"C\"",
    )
        .bind(id(41).as_slice()).bind(QUEST).fetch_all(&h.pool).await?;
    assert_eq!(tracks, expected);
    let receipts: Vec<String> = sqlx::query_scalar(
        "SELECT transition_key FROM game_character_quest_receipts
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(QUEST)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(receipts, [callback.key.as_str()]);
    Ok(())
}

async fn mission(h: &Harness, track: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND track_key=$3",
    )
    .bind(id(41).as_slice())
    .bind(QUEST)
    .bind(format!(
        "oteryn:quest-progress/crystalserver/quest/u15_24/targuna/{track}"
    ))
    .fetch_one(&h.pool)
    .await?)
}

#[test]
fn arrival_once_then_lizzie() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(QUEST, 256 << 20, || {
            check_sterling_reward()?;
            let at = arrival()?.selector.position.ok_or("arrival position")?;
            // Start one step west of the ferry landing at level 12, free account.
            quest_npc_scenario(at, Some(12), false, 16, |owner, a, h| {
                Box::pin(async move {
                    let callback = arrival()?;
                    let actor = a.runtime_actor.ok_or("actor")?;
                    let landing = callback.selector.position.ok_or("landing")?;
                    assert!(
                        callback
                            .selector
                            .position_aliases
                            .iter()
                            .any(|p| p.x == landing.x
                                && p.y + 1 == landing.y
                                && p.floor == landing.floor)
                    );
                    // The next arrival tile must not issue another receipt.
                    for direction in [StepDirection::East, StepDirection::North] {
                        let (step, duration) =
                            owner.paced_step(actor, a.game_session_id, direction).await;
                        assert_eq!(step.disposition, StepDisposition::Moved);
                        assert_arrival(h, &callback).await?;
                        owner.clock_origin = owner
                            .clock_origin
                            .checked_sub(duration.unwrap_or_default())
                            .ok_or("step clock")?;
                    }
                    // Place the three quest givers within speaking distance of the player.
                    let [npc, sterling, emiliana] = install(
                        owner,
                        a,
                        [
                            "oteryn:npc.lizzie",
                            "oteryn:npc.sterling",
                            "oteryn:npc.emiliana",
                        ],
                    )
                    .await?;
                    assert_eq!(
                        talk(owner, a, npc, 101, "hi").await?,
                        ["Hey there. I need your help urgently, we have to {save} Targuna!"]
                    );
                    // Premature confirmation must not accept a mission.
                    talk_outcome(owner, a, npc, 102, "yes").await?;
                    assert_arrival(h, &callback).await?;
                    for (command, npc, opening, track, stage) in [
                        (103, npc, "save", "ancient_enemy/mission", 2),
                        (106, sterling, "mission", "long_lost_treasure/mission", 1),
                        (109, emiliana, "help", "burning_heart/mission", 1),
                    ] {
                        for (offset, word) in ["hi", opening, "yes"].into_iter().enumerate() {
                            let command = command + u64::try_from(offset)?;
                            let outcome = talk_outcome(owner, a, npc, command, word).await?;
                            assert_eq!(
                                outcome.disposition,
                                NpcIntentDisposition::Ok,
                                "{track}: {word}"
                            );
                        }
                        assert_eq!(mission(h, track).await?, stage, "{track}");
                    }
                    eprintln!("POSTGRES_CASE_EXECUTED {QUEST} arrival once, then three missions");
                    Ok(())
                })
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {QUEST} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
