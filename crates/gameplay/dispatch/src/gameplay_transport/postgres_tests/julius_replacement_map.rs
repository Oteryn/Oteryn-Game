use super::TestResult;
use super::classic_quests_fixtures::{install_positions, talk};
use super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack;
use super::m39_bone_journey_fixtures::{carried, stage};
use super::npc_placement_fixtures::published;
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use super::rottin_rewards_fixtures::seed_tracks;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

const NPC: &str = "oteryn:npc.julius";

fn julius_position() -> TestResult<Position> {
    let row = published(NPC)?.ok_or("Julius placement")?;
    let part = |key: &str| row["cell"][key].as_i64().ok_or("published cell");
    Ok(Position {
        x: u16::try_from(part("x")?)?,
        y: u16::try_from(part("y")?)?,
        floor: i8::try_from(-part("floor")?)?,
    })
}

#[test]
fn julius_replaces_missing_map_without_advancing_mission() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_with_stack("julius-replacement-map", 256 << 20, || {
        quest_npc_scenario(
            julius_position()?,
            Some(40),
            true,
            16,
            |owner, admitted, h| {
                Box::pin(async move {
                    let mission = "oteryn:quest-progress/quest/u8_4/blood_brothers/mission04";
                    seed_tracks(h, owner, admitted, &[(mission, 1)]).await?;
                    let [actor] =
                        install_positions(owner, admitted, [NPC], [julius_position()?]).await?;
                    talk(owner, admitted, actor, 600, "hi").await?;
                    assert_eq!(carried(h, 8200).await?, 0);
                    talk(owner, admitted, actor, 601, "map").await?;
                    assert_eq!(
                        carried(h, 8200).await?,
                        1,
                        "Julius must replace the missing map"
                    );
                    assert_eq!(stage(h, mission).await?, Some(1));
                    talk(owner, admitted, actor, 602, "map").await?;
                    assert_eq!(
                        carried(h, 8200).await?,
                        1,
                        "a carried map cannot be duplicated"
                    );
                    let tracks: i32 = sqlx::query_scalar(
                    "SELECT cardinality(track_keys) FROM game_character_quest_receipts WHERE transition_key=$1",
                )
                .bind("oteryn:quest-npc/blood_brothers/julius/replace-map")
                .fetch_one(&h.pool)
                .await?;
                    assert_eq!(tracks, 0);
                    eprintln!("PG_EXECUTED julius_replaces_missing_map_without_advancing_mission");
                    Ok(())
                })
            },
        )
    })
}
