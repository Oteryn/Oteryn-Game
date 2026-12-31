//! Fandom Bear Room Quest/Spoiler, Crystal 201189f8 tile_pick.lua:18 and
//! chest.lua:467-474,1457-1480. The bear is a live obstacle, not a storage gate.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quest_native_fixtures::{
        expect_step, reward, use_carried_key, use_object, use_tool, walk_to,
    },
    explorer_brooch_journey_fixtures::{Route, cell, run},
    fixture::{Harness, debug},
    l6_paradox_native_fixtures::at,
    quest_journey_document_fixtures::{Action, Gift, load},
};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::{
    world_object::UseDisposition::{Committed, Locked},
    world_spatial::{StepDirection::North, StepDisposition::Moved},
};

const BEAR: &str = "oteryn:creature.bear";

#[test]
fn bear_room_from_pick_to_three_chests() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    #[derive(serde::Deserialize)]
    struct Identity {
        quest: &'static str,
        steps: Vec<serde_json::Value>,
    }
    let Identity { quest, steps } = serde_json::from_str(include_str!(
        "../../../../../../tools/content-schema/quest-authoring/journeys/bear_room_quest.json"
    ))?;
    // World region-z07-x125-y125.b3, one square south of the abandoned
    // building's hole (385). The surface approach has no quest JSON selector.
    let start = cell(32101, 32131, 7);
    let spawns: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/world/spawns/spawns-38000-39999.json"
    ))?;
    let chest: Position =
        serde_json::from_value(steps.last().ok_or("last claim")?["claim"].clone())?;
    let bear = spawns["records"]
        .as_array()
        .ok_or("spawn records")?
        .iter()
        .flat_map(|r| r["declaration"]["points"].as_array().into_iter().flatten())
        .filter(|p| p["creature"] == BEAR)
        .map(|p| serde_json::from_value::<Position>(p["cell"].clone()))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|p| p.floor == -chest.floor)
        .min_by_key(|p| p.x.abs_diff(chest.x) + p.y.abs_diff(chest.y))
        .ok_or("room bear")?;
    let route = Route {
        quest,
        start,
        spawn: Some((BEAR, cell(bear.x, bear.y, bear.floor))),
    };
    run(
        "bear-room-full",
        route,
        async move |owner, h, mut player, _| {
            let doc = load("bear_room_quest")?;
            assert_eq!(quest, doc.quest);
            assert!(doc.journey && doc.completes && !doc.premium && doc.level.is_none());
            let ladder = doc
                .steps
                .iter()
                .find_map(|s| match s.action {
                    Action::Use(p, _, _) if s.at.is_some() => Some(p),
                    _ => None,
                })
                .ok_or("key room ladder")?;
            let mud = Position {
                floor: ladder.floor + 1,
                ..ladder
            };
            let fence = player.item_fence.ok_or("item fence")?;
            // Prepare only outside equipment.
            super::arena_match_fixtures::fixture::equip_weapon(h, "oteryn:item.tibia.i3300")
                .await?;
            for (n, item) in ["oteryn:item.tibia.i3456", "oteryn:item.tibia.i3003"]
                .into_iter()
                .enumerate()
            {
                super::quest_world_callbacks_fixtures::input_item(
                    owner,
                    fence,
                    &Offering {
                        position: mud,
                        item: item.into(),
                        count: 1,
                    },
                    900 + u64::try_from(n)?,
                    true,
                )
                .await?;
            }
            expect_step(owner, &mut player, North, Moved).await?;
            assert_eq!(
                at(owner, &player).await?,
                Position {
                    x: start.x,
                    y: start.y - 1,
                    floor: start.floor - 1
                }
            );
            // Follow the three open holes to the minotaur room. walk_to
            // checks each STEP and floor change against the published map.
            walk_to(
                owner,
                &mut player,
                Position {
                    y: mud.y + 1,
                    ..mud
                },
                0,
            )
            .await?;
            assert_eq!(
                use_tool(owner, &mut player, 3456, mud, 0, 0).await?,
                Committed
            );
            expect_step(owner, &mut player, North, Moved).await?;
            assert_eq!(at(owner, &player).await?, ladder);
            let mut expected = Vec::new();
            let mut fought = false;
            for (i, s) in doc.steps.iter().enumerate() {
                match s.action {
                    Action::Walk(p, reach) => {
                        walk_to(owner, &mut player, p, reach).await?;
                    }
                    Action::Use(p, ordinal, result) => {
                        assert_eq!(result, Committed);
                        assert_eq!(use_object(owner, &mut player, p, ordinal).await?, result);
                        if let Some(landing) = s.at {
                            assert_eq!(at(owner, &player).await?, landing);
                            // The pick hole is still open. Walk around its west edge
                            // before asking the base-map pathfinder for the switch.
                            expect_step(
                                owner,
                                &mut player,
                                oteryn_protocol_oteryn::world_spatial::StepDirection::West,
                                Moved,
                            )
                            .await?;
                            expect_step(owner, &mut player, North, Moved).await?;
                        }
                    }
                    Action::Key(door, number) => {
                        assert_eq!(use_object(owner, &mut player, door, 1).await?, Locked);
                        expect_step(
                            owner,
                            &mut player,
                            North,
                            oteryn_protocol_oteryn::world_spatial::StepDisposition::Blocked,
                        )
                        .await?;
                        use_carried_key(owner, &player, h, door, number).await?;
                        walk_to(
                            owner,
                            &mut player,
                            Position {
                                floor: -bear.floor,
                                ..bear
                            },
                            1,
                        )
                        .await?;
                        kill_bear(owner, &mut player).await?;
                        fought = true;
                    }
                    Action::Claim(p, ordinal) => {
                        assert_eq!(fought, p.floor == mud.floor);
                        reward(owner, &mut player, p, ordinal).await?;
                        expected.extend_from_slice(&s.gives);
                        assert_rewards(h, &expected).await?;
                    }
                    _ => return Err("unexpected Bear Room step".into()),
                }
                let state = h
                    .root
                    .read_character_quest_state(owner.character, fence.character_id)
                    .await
                    .map_err(debug)?;
                let last = i + 1 == doc.steps.len();
                assert_eq!(
                    state.states().get(quest).is_some_and(|q| q.completed),
                    last,
                    "{}",
                    s.label
                );
                if let Some(tracks) = if last {
                    Some(&doc.tracks)
                } else {
                    s.tracks.as_ref()
                } {
                    for (track, value) in tracks {
                        assert_eq!(state.tracks().get(track), Some(value), "{track}");
                    }
                }
            }
            assert!(fought);
            Ok(())
        },
    )
}

async fn assert_rewards(h: &Harness, expected: &[Gift]) -> TestResult {
    let roots: Vec<(String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity::bigint,k.key_number::bigint
         FROM game_reward_claim_mint_receipts r
         JOIN game_item_container_entries b USING(item_instance_id)
         JOIN game_item_instances i USING(item_instance_id)
         LEFT JOIN game_item_keys k USING(item_instance_id)
         WHERE i.lifecycle=1 ORDER BY 1 LIMIT 5",
    )
    .fetch_all(&h.pool)
    .await?;
    let mut wanted = expected
        .iter()
        .map(|g| (g.item.clone(), g.quantity, g.key))
        .collect::<Vec<_>>();
    wanted.sort();
    assert_eq!(roots, wanted);
    let contents: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT b.definition_production_key,i.definition_production_key,i.quantity::bigint
         FROM game_reward_claim_mint_receipts r
         JOIN game_item_instances b USING(item_instance_id)
         JOIN game_item_nested_entries n ON n.parent_item_instance_id=b.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id=n.item_instance_id
         WHERE i.lifecycle=1 ORDER BY 1,2 LIMIT 3",
    )
    .fetch_all(&h.pool)
    .await?;
    let mut children = expected
        .iter()
        .flat_map(|g| {
            g.contents
                .iter()
                .map(|c| (g.item.clone(), c.item.clone(), c.quantity))
        })
        .collect::<Vec<_>>();
    children.sort();
    assert_eq!(contents, children);
    Ok(())
}

async fn kill_bear(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::kill_reward::DrainOutcome;
    use oteryn_protocol_oteryn::attack::{
        COMMAND_TYPE_ATTACK_TARGET_INTENT, encode_attack_target_intent,
    };
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
    let bear = {
        let runtime = owner.runtime.lock().await;
        runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|row| runtime.matches_live_creature_identity(row.actor, BEAR.as_bytes()))
            .ok_or("live Bear Room bear")?
    };
    let target = EntityRef {
        identity: bear.actor.placement_identity(),
        generation: bear.generation,
    };
    super::annihilator_combat::command(
        owner,
        player,
        COMMAND_TYPE_ATTACK_TARGET_INTENT,
        encode_attack_target_intent(Some(&target)).map_err(debug)?,
    )
    .await?;
    let session = player.game_session_id;
    let actor = player.runtime_actor.ok_or("fighting actor")?;
    for _ in 0..64 {
        owner.clock_origin -= std::time::Duration::from_secs(3);
        owner.refresh_attack_weapon(actor, session).await;
        owner.drain_auto_attacks().await;
        if owner
            .states
            .attack
            .lock()
            .await
            .kills()
            .has_session(session)
        {
            break;
        }
    }
    assert!(
        owner
            .states
            .attack
            .lock()
            .await
            .kills()
            .has_session(session),
        "source bear must die to normal player swings"
    );
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            owner.root.await_ready().await?;
            if owner.drain_kill_rewards(session).await == DrainOutcome::Drained {
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    Ok(())
}
