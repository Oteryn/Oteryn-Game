//! Flower Month slice. Seeds are tradeable, so take the bought-seeds route.
//! The garden is an optional hunting ground, not a prerequisite for Rosemarie.
use super::TestResult;
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::Harness;
use super::m39_bone_journey_fixtures::carried;
use super::qengine_rewards_fixtures::talk_outcome;
use super::quest_world_callbacks_fixtures::{input_item, npc_scenario};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_gameplay_world_change::daily::DailyWorldChanges;
use std::time::Instant;

// Crystal 201189f8 data-global/npc/rosemarie.lua and Fandom Rosemarie/Transcripts.
// There is no authored exchange row to read these from yet.
const SEEDS: u32 = 647;
const PRICE: u16 = 5;
// The donor gives 306 (empty), but describes a planted pot (316).
async fn assert_unspent(h: &Harness) -> TestResult {
    let pots: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/items/watering-pots.json"
    )))?;
    assert_eq!(carried(h, SEEDS).await?, i64::from(PRICE));
    for kind in ["empty_pot", "seed_pot"] {
        let id = u32::try_from(pots[kind].as_u64().ok_or("missing pot id")?)?;
        assert_eq!(carried(h, id).await?, 0, "{kind}");
    }
    Ok(())
}

fn june_visitor() -> TestResult<(&'static str, Position)> {
    let day = |month| DailyWorldChanges::roll(1, month, 1, |_| u64::MAX);
    let june = day(6);
    assert!(june.flower_month);
    let (key, (x, y, z)) = june
        .npcs()
        .find(|(key, _)| *key == "oteryn:npc.rosemarie")
        .ok_or("missing June visitor")?;
    for month in [5, 7] {
        let outside = day(month);
        assert!(!outside.flower_month);
        assert!(!outside.npcs().any(|(npc, _)| npc == key));
    }
    Ok((key, Position { x, y, floor: -z }))
}

#[test]
fn june_rosemarie_seed_exchange_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "flower-month";
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            npc_scenario(june_visitor()?.1, |owner, admitted, h| {
                Box::pin(async move {
                    let (key, position) = june_visitor()?;
                    let [npc] = install_positions(owner, admitted, [key], [position]).await?;
                    let fence = owner
                        .current_quest_fence(admitted.game_session_id)
                        .await
                        .map_err(|_| "item fence")?
                        .ok_or("missing fence")?;
                    input_item(
                        owner,
                        fence.item_fence(),
                        &Offering {
                            position,
                            item: format!("oteryn:item.tibia.i{SEEDS}"),
                            count: PRICE,
                        },
                        80,
                        true,
                    )
                    .await?;
                    assert_unspent(h).await?;

                    let greeting = talk(owner, admitted, npc, 601, "hi").await?;
                    assert!(
                        greeting
                            .iter()
                            .any(|line| line.contains("nature's blessing")),
                        "{greeting:?}"
                    );
                    // A bare confirmation cannot spend even the full price.
                    talk_outcome(owner, admitted, npc, 602, "yes").await?;
                    assert_unspent(h).await?;

                    let offer = talk(owner, admitted, npc, 603, "offer").await?;
                    assert!(
                        offer
                            .iter()
                            .any(|line| line.contains("seeds") && line.contains("flowerpots")),
                        "{offer:?}"
                    );
                    // Probe the missing topic and confirmation. Neither a stray
                    // yes nor a repeated yes can mint a pot without an offer.
                    for (id, word) in [(604, "seeds"), (605, "yes"), (606, "yes")] {
                        let reply = talk_outcome(owner, admitted, npc, id, word).await?;
                        eprintln!(
                            "POSTGRES_FLOWER_MONTH {word} disposition={:?} reply={:?}",
                            reply.disposition,
                            reply.conversation.map(|c| c.lines)
                        );
                        assert_unspent(h).await?;
                    }
                    Ok(())
                })
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
