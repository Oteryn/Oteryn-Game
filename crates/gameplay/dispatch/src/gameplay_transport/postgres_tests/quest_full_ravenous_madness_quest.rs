//! Slice through Hector's hunt. The authored arena, sample and delivery have no live bindings.
use super::TestResult;
use super::classic_quests_fixtures::{install_positions, talk};
use super::creature_death_fixtures::death;
use super::fixture::debug;
use super::m39_bone_journey_fixtures::carried;
use super::qengine_kill_stories_fixtures::move_actor;
use super::qengine_rewards_fixtures::talk_outcome;
use super::quest_collect_owed_fixtures::track;
use super::quest_world_callbacks_fixtures::{local, scenario::quest_npc_scenario};
use super::questpc7_native_deaths_fixtures::prepare_native_hunter;
use oteryn_gameplay_quests::quest::{native_kills, reward_callbacks, world_callbacks::Position};
use serde_json::Value;
use std::time::Instant;

const NAME: &str = "ravenous-madness-hunt";
const HECTOR: &str = "oteryn:npc.hector_the_mentor";

fn hector() -> TestResult<Position> {
    let placements: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00500-00999.json"
    )))?;
    let row = placements["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .find(|row| row["declaration"]["npc"] == HECTOR)
        .ok_or("Hector placement")?;
    let mut cell: Position = serde_json::from_value(row["declaration"]["cell"].clone())?;
    cell.floor = -cell.floor;
    Ok(cell)
}

fn hunt() -> TestResult {
    // Free account at the minimum level. Seat the player at the den entrance and
    // back at Hector between conversations. Encounter actors stand in for spawns.
    quest_npc_scenario(hector()?, Some(8), false, 24, |owner, a, h| {
        Box::pin(async move {
            let hunt = native_kills::counter(
                "oteryn:quest-transition/native-kills/ravenous-madness-wolves",
            )
            .ok_or("wolf counter")?;
            let callbacks = reward_callbacks::embedded_callbacks()?;
            let report = callbacks
                .iter()
                .find(|c| c.quest == hunt.quest && c.key.ends_with("/report"))
                .ok_or("Hector report")?;
            assert_eq!(report.npc, HECTOR);
            assert_eq!(hunt.maximum, 20);
            assert_eq!(hunt.creature, "oteryn:creature.rabid_wolf");
            let [npc] = install_positions(owner, a, [HECTOR], [hector()?]).await?;
            prepare_native_hunter(owner, a).await?;
            let actor = a.runtime_actor.ok_or("player")?;
            let home = owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            let areas: Value = serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/areas/hunting-places/hunting-places-00000-00444.json"
            )))?;
            let den = areas["records"]
                .as_array()
                .ok_or("areas")?
                .iter()
                .find(|row| row["declaration"]["name"] == "Thais Wolf Den")
                .ok_or("wolf den")?;
            let mut entrance = den["declaration"]["position"].clone();
            entrance
                .as_object_mut()
                .ok_or("den position")?
                .remove("coordinate_frame");
            let mut at: Position = serde_json::from_value(entrance)?;
            at.floor = -at.floor;

            talk(owner, a, npc, 600, "hi").await?;
            talk(owner, a, npc, 601, "mission").await?;
            assert_eq!(track(h, hunt.gate).await?, 1);
            move_actor(owner, actor, local(at)).await?;
            death(owner, a, "oteryn:creature.ragged_rabid_wolf", 602).await?;
            assert_eq!(track(h, hunt.track).await?, 0, "wrong wolf species");

            for n in 1..=hunt.maximum {
                death(owner, a, hunt.creature, 608 + u64::try_from(n)?).await?;
                assert_eq!(track(h, hunt.track).await?, n);
                if n == hunt.maximum - 1 {
                    move_actor(owner, actor, home).await?;
                    talk(owner, a, npc, 630, "hi").await?;
                    talk_outcome(owner, a, npc, 631, "report").await?;
                    assert_eq!(track(h, hunt.gate).await?, 1);
                    assert_eq!(carried(h, 3084).await?, 0);
                    move_actor(owner, actor, local(at)).await?;
                }
            }
            move_actor(owner, actor, home).await?;
            talk(owner, a, npc, 650, "hi").await?;
            assert_eq!(talk(owner, a, npc, 651, "report").await?, report.reply);
            assert_eq!(track(h, hunt.gate).await?, 2);
            let replay = talk_outcome(owner, a, npc, 652, "report").await?;
            assert_ne!(
                replay.conversation.map(|c| c.lines).as_ref(),
                Some(&report.reply)
            );
            assert_eq!(track(h, hunt.gate).await?, 2);
            assert_eq!(track(h, hunt.track).await?, hunt.maximum);
            assert_eq!(
                carried(h, 3084).await?,
                0,
                "Protection Amulet is not a hunt reward"
            );
            let complete: bool = sqlx::query_scalar(
                "SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE quest_key=$1",
            ).bind(hunt.quest).fetch_one(&h.pool).await?;
            assert!(!complete, "the hunt alone cannot finish the quest");
            eprintln!("POSTGRES_HUNT_VERIFIED {}", hunt.quest);
            Ok(())
        })
    })
}

#[test]
fn hector_hunt_stops_before_trollwut() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, hunt);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
