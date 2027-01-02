//! Level 25, Premium, at Tereban. The hand-in fixture supplies the six shop
//! materials and stages both creature deaths. Corpse USE earns sinew and scale.
//! Slice ends with the cape and XP. The NPC writer cannot pay the 8,000 gp.
use super::TestResult;
use super::classic_quests_fixtures::{install_positions, talk};
use super::fathers_burden_fixtures::{PREFIX, exercise};
use super::m39_bone_journey_fixtures::stage;
use super::qengine_rewards_fixtures::talk_outcome;
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use std::time::Instant;

const NAME: &str = "tereban_acceptance_to_cape_slice";
const NPC: &str = "oteryn:npc.tereban";

fn placement() -> TestResult<Position> {
    let row = super::npc_placement_fixtures::published(NPC)?.ok_or("Tereban placement")?;
    let mut at: Position = serde_json::from_value(row["cell"].clone())?;
    at.floor = -at.floor;
    Ok(at)
}

// Crystal door_quest.lua:680-686 uses the same quest-log action at all seven gates.
fn door_action(log: &str) -> TestResult<u16> {
    let data: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/world-authoring/samples/quest-door-bindings.json"
    )))?;
    let mut doors = data["bindings"]
        .as_array()
        .ok_or("door bindings")?
        .iter()
        .filter(|row| row["track"] == log);
    let first = doors.next().ok_or("Tereban quest door")?;
    for door in doors {
        assert_eq!(door["action"], first["action"]);
    }
    Ok(serde_json::from_value(first["action"].clone())?)
}

#[test]
fn tereban_acceptance_to_cape_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
        quest_npc_scenario(placement()?, Some(25), true, 16, |owner, player, h| {
            Box::pin(async move {
                let [npc] = install_positions(owner, player, [NPC], [placement()?]).await?;
                let progress = format!("{PREFIX}progress");
                let status = format!("{PREFIX}status");
                let log = format!("{PREFIX}quest_log");
                let action = door_action(&log)?;
                assert!(
                    !owner
                        .states
                        .door_storage_met(player.game_session_id, action)
                );
                talk(owner, player, npc, 2400, "hi").await?;
                // Before acceptance a material must not capture the next "yes".
                let early = talk_outcome(owner, player, npc, 2401, "strong sinew").await?;
                assert!(
                    !early
                        .conversation
                        .is_some_and(|c| c.lines.iter().any(|s| s.contains("required sinew")))
                );
                assert_eq!(stage(h, &status).await?, None);
                let offer = talk(owner, player, npc, 2402, "mission").await?;
                assert!(offer.iter().any(|s| s.contains("four sons")));
                talk(owner, player, npc, 2403, "yes").await?;
                assert_eq!(stage(h, &status).await?, Some(1));
                assert_eq!(stage(h, &log).await?, Some(1));
                assert!(
                    owner
                        .states
                        .door_storage_met(player.game_session_id, action)
                );
                assert_eq!(stage(h, &progress).await?, Some(0));
                let pending = talk(owner, player, npc, 2404, "mission").await?;
                assert!(pending.iter().any(|s| s.contains("I need the parts")));
                assert_eq!(stage(h, &status).await?, Some(1));

                let authority = owner.character;
                exercise(owner, player, h, authority, npc).await
            })
        })
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?}",
        start.elapsed()
    );
    Ok(())
}
