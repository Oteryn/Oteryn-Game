//! Stage Premium and a player one tile north of Chondur. The shared exchange
//! supplies the tradeable drops, then talks to him without seeding quest state.
use super::TestResult;
use super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::time::Instant;

const NAME: &str = "stampor_mount_full_journey";
const NPC: &str = "oteryn:npc.chondur";

#[test]
fn stampor_mount_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        NAME,
        256 << 20,
        || {
            let placement =
                super::npc_placement_fixtures::published(NPC)?.ok_or("Chondur placement")?;
            let mut at: Position = serde_json::from_value(placement["cell"].clone())?;
            at.floor = -at.floor;
            at.y = at.y.checked_sub(1).ok_or("north of Chondur")?;
            quest_npc_scenario(at, None, true, 16, |owner, admitted, h| {
                Box::pin(async move {
                    let rewards = || {
                        sqlx::query_as::<_, (i64, i64)>(
                                "SELECT (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1),
                                        (SELECT count(*) FROM game_character_quest_tracks WHERE track_key=$2 AND value=1)"
                            )
                            .bind("oteryn:achievement/thick_skinned")
                            .bind("oteryn:quest-progress/stampor/received")
                            .fetch_one(&h.pool)
                    };
                    assert_eq!(rewards().await?, (0, 0));
                    // hi, stampor, yes one hoof short, mount, yes, then a fully funded
                    // replay. Checks item custody, reward receipt and visible Stampor.
                    super::s06_stampor_fixtures::exercise(owner, admitted, h).await?;
                    assert_eq!(rewards().await?, (1, 1));

                    let npc = {
                        let runtime = owner.runtime.lock().await;
                        runtime
                            .visible_entities()
                            .npcs
                            .into_iter()
                            .find_map(|npc| {
                                (runtime.npc_key(npc.actor) == Some(NPC)).then_some(EntityRef {
                                    identity: npc.actor.placement_identity(),
                                    generation: npc.generation,
                                })
                            })
                            .ok_or("Chondur")?
                    };
                    let reply = super::qengine_rewards_fixtures::talk_outcome(
                        owner, admitted, npc, 107, "mount",
                    )
                    .await?;
                    // Crystal 201189f8 data-global/npc/chondur.lua:151-158.
                    assert_eq!(
                        reply.conversation.ok_or("owned Stampor")?.lines,
                        ["You already have stampor mount."]
                    );
                    Ok(())
                })
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
