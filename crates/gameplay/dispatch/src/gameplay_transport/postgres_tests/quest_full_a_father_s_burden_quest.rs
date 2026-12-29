//! Level 25, Premium, at Tereban. The hand-in fixture supplies the six shop
//! materials and stages both creature deaths. Corpse USE earns sinew and scale.
//! Slice ends with the cape and XP. The NPC writer cannot pay the 8,000 gp.
use super::TestResult;
use super::classic_quests_fixtures::{install_positions, talk};
use super::fathers_burden_fixtures::{PREFIX, exercise};
use super::fixture::debug;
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
                assert_eq!(stage(h, &format!("{PREFIX}quest_log")).await?, Some(1));
                assert_eq!(stage(h, &progress).await?, Some(0));
                let pending = talk(owner, player, npc, 2404, "mission").await?;
                assert!(pending.iter().any(|s| s.contains("I need the parts")));
                assert_eq!(stage(h, &status).await?, Some(1));

                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                exercise(owner, player, h, &authority, npc).await
            })
        })
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?}",
        start.elapsed()
    );
    Ok(())
}
