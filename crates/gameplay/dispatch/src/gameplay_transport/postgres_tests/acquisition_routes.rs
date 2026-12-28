//! Real inventory USE and NPC dispatch against the embedded catalogue.
use super::classic_quests_fixtures::talk;
use super::fixture::{Harness, debug};
use super::m39_bone_journey_fixtures::carried;
use super::qengine_rewards_fixtures::talk_outcome;
use super::quest_world_callbacks_fixtures::scenario::after_brainstealer;
use super::quest_world_callbacks_fixtures::{input_item, npc_scenario};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use std::num::NonZeroU64;

fn run_case(name: &'static str, body: impl FnOnce() -> TestResult + Send + 'static) -> TestResult {
    let start = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run(name, body);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn carry(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    position: Position,
    items: &[u32],
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    for (i, item) in items.iter().enumerate() {
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position,
                item: format!("oteryn:item.tibia.i{item}"),
                count: 1,
            },
            80 + u64::try_from(i)?,
            true,
        )
        .await?;
    }
    Ok(())
}

#[test]
fn tainted_souls_consecrates_one_talisman() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    // Inventory-only use. Reuse the NPC scenario's ordinary staging cell (orc_king_greeting.rs).
    const AT: Position = Position {
        x: 33294,
        y: 31677,
        floor: -15,
    };
    run_case("tainted-souls", || {
        npc_scenario(AT, |owner, admitted, h| {
            Box::pin(async move {
                // Crystal 201189f8 the_tainted_soul/actions_star_herb.lua:1-19 and Fandom pages 75293, 61538, 75049, 75050.
                carry(owner, admitted, AT, &[3736, 10297, 133, 133]).await?;
                super::qd_world_fixtures::select_talk_capabilities(
                    owner,
                    admitted,
                    &[4, 6, 11, 15, 18],
                )?;
                let index = owner
                    .active_generation
                    .and_then(|g| g.native_gameplay())
                    .and_then(|n| n.item_index())
                    .ok_or("item index")?;
                let reference = |id| {
                    index
                        .definition_ref(
                            "Item",
                            &format!("oteryn:item.tibia.i{id}"),
                            "definition-r1",
                        )
                        .ok_or("item definition")
                };
                let payload = encode_item_use_intent(&UseIntent {
                    target: UseTarget::Item(NonZeroU64::MIN),
                    use_with: None,
                    use_with_map_item: Some(MapUseTarget::Item(
                        NonZeroU64::new(2).ok_or("target")?,
                    )),
                    use_with_position: None,
                })
                .map_err(debug)?;
                use UseDisposition::{Committed, NothingToUse};
                for (source, target, expected, counts) in [
                    (133, 10297, NothingToUse, [1, 1, 2, 0, 0]),
                    (3736, 10297, Committed, [0, 0, 2, 1, 0]),
                    (133, 22008, Committed, [0, 0, 1, 0, 1]),
                    (133, 22009, NothingToUse, [0, 0, 1, 0, 1]),
                ] {
                    let command = admitted.continuity.next_command_id;
                    let (next, outcome, sent) = super::item_craft_fixtures::exchange_carried(
                        owner,
                        *admitted,
                        command,
                        &payload,
                        Some(reference(source)?),
                        Some(reference(target)?),
                    )
                    .await?;
                    *admitted = next;
                    assert_eq!(outcome, expected, "{source} on {target}");
                    if expected == Committed {
                        // The same command id and bytes answer from the receipt and craft nothing more.
                        let (next, replay, _) = super::item_craft_fixtures::exchange_carried(
                            owner, *admitted, command, &sent, None, None,
                        )
                        .await?;
                        *admitted = next;
                        assert_eq!(replay, Committed, "replayed {source} on {target}");
                    }
                    for (item, count) in [3736, 10297, 133, 22008, 22009].into_iter().zip(counts) {
                        assert_eq!(
                            carried(h, item).await?,
                            count,
                            "{item} after {source} on {target}"
                        );
                    }
                }
                eprintln!(
                    "Verified Tainted Souls inventory after four USE commands and two replays"
                );
                Ok(())
            })
        })
    })
}

async fn track(h: &Harness, key: &str) -> TestResult<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1 AND character_id=encode($2,'hex')::uuid").bind(key).bind(super::fixture::id(41).as_slice()).fetch_optional(&h.pool).await?)
}

#[test]
fn gnomevisor_exchanges_one_crystal_after_brainstealer() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    // The shared finale starts after research, then earns shield 7 via the fight and report.
    run_case("shellodon", || {
        after_brainstealer(|owner, a, h| {
            Box::pin(async move {
                use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
                let npc = {
                    let runtime = owner.runtime.lock().await;
                    runtime
                        .visible_entities()
                        .npcs
                        .into_iter()
                        .find_map(|npc| {
                            (runtime.npc_key(npc.actor) == Some("oteryn:npc.gnomevisor")).then_some(
                                EntityRef {
                                    identity: npc.actor.placement_identity(),
                                    generation: npc.generation,
                                },
                            )
                        })
                        .ok_or("Gnomevisor")?
                };
                // Shellodon and Eldritch Crystal, Fandom 94808 and 94691.
                let grants = || {
                    sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key='oteryn:content.mount.shellodon/quest-grant'").fetch_one(&h.pool)
                };
                let achievements = || {
                    sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/shell_we_take_a_ride'").fetch_one(&h.pool)
                };
                const TRACK: &str = "oteryn:quest-progress/too-hot/shellodon";
                assert_eq!(carried(h, 36835).await?, 0);
                talk(owner, a, npc, 707, "shellodon").await?;
                talk_outcome(owner, a, npc, 708, "yes").await?;
                assert_eq!(track(h, TRACK).await?, None);
                assert_eq!((grants().await?, achievements().await?), (0, 0));
                carry(
                    owner,
                    a,
                    super::too_hot_finale_fixtures::START,
                    &[36835, 36835],
                )
                .await?;
                assert_eq!(carried(h, 36835).await?, 2);
                talk(owner, a, npc, 709, "shellodon").await?;
                let reply = talk(owner, a, npc, 710, "yes").await?;
                assert!(
                    reply.iter().any(|line| line.contains("Shellodon")),
                    "{reply:?}"
                );
                for replay in [false, true] {
                    if replay {
                        talk_outcome(owner, a, npc, 711, "shellodon").await?;
                        talk_outcome(owner, a, npc, 712, "yes").await?;
                    }
                    assert_eq!(carried(h, 36835).await?, 1);
                    assert_eq!(track(h, TRACK).await?, Some(1));
                    assert_eq!((grants().await?, achievements().await?), (1, 1));
                }
                eprintln!("Verified Shellodon, achievement and crystal balance");
                Ok(())
            })
        })
    })
}
