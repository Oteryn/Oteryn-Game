use super::fixture::{Harness, debug};
use super::qengine_rewards_fixtures::talk;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::npc_rules::{NpcRuleCatalog, NpcRuleEffect, NpcRuleGuard};
use oteryn_gameplay_quests::quest::{
    kill_objectives::SPIKE_HUNTS, reward_callbacks, world_callbacks::Position,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_world_bundle::npc::{Direction, Npc, Placement, Table};
use std::time::Instant;

#[test]
fn spike_hunts_parcels_and_undercover_reports_earn_fame() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "spike-tasks";
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            let (x, y, z) = SPIKE_HUNTS.iter().next().ok_or("upper hunt")?.minimum;
            let start = Position {
                x: x.try_into()?,
                y: y.try_into()?,
                floor: (-z).try_into()?,
            };
            super::quest_world_callbacks_fixtures::scenario::quest_npc_scenario(
                start,
                None,
                true,
                32,
                |owner, player, h| Box::pin(play(owner, player, h)),
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn track(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),0)",
    )
    .bind(key)
    .fetch_one(&h.pool)
    .await?)
}

async fn xp(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state")
            .fetch_one(&h.pool)
            .await?,
    )
}

// Preserve repeated placements of the same Trooper key, unlike single-NPC lookup.
fn placements(keys: &[&str]) -> TestResult<Table> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let read = |path: &str| -> TestResult<serde_json::Value> {
        Ok(serde_json::from_slice(&std::fs::read(root.join(path))?)?)
    };
    let mut rows = std::collections::BTreeMap::<String, Vec<Placement>>::new();
    for shard in read("content/world/npc-placements/index.json")?["shards"]
        .as_array()
        .ok_or("shards")?
    {
        let doc = read(shard.as_str().ok_or("path")?)?;
        for record in doc["records"].as_array().ok_or("records")? {
            let row = &record["declaration"];
            let key = row["npc"].as_str().ok_or("npc")?;
            if keys.contains(&key) {
                let part = |field: &str| row["cell"][field].as_i64().ok_or("placement");
                assert_eq!(row["direction"], "north");
                rows.entry(key.into()).or_default().push(Placement {
                    x: part("x")?.try_into()?,
                    y: part("y")?.try_into()?,
                    floor: (-part("floor")?).try_into()?,
                    direction: Direction::North,
                });
            }
        }
    }
    Ok(Table {
        npcs: rows
            .into_iter()
            .map(|(key, mut placements)| {
                placements.sort_by_key(Placement::order);
                Npc { key, placements }
            })
            .collect(),
    })
}

async fn approach(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &AdmittedSession,
    npc: EntityRef,
) -> TestResult {
    let mut runtime = owner.runtime.lock().await;
    let actor = player.runtime_actor.ok_or("player")?;
    let before = runtime.read_actor_position(actor).map_err(debug)?;
    let contact = runtime
        .visible_entities()
        .npcs
        .into_iter()
        .find(|n| n.actor.placement_identity() == npc.identity && n.generation == npc.generation)
        .ok_or("contact")?;
    let at = runtime
        .read_movement_actor_position(contact.actor)
        .map_err(debug)?
        .position();
    runtime
        .relocate_arena_player(
            actor,
            player.game_session_id,
            before,
            MovementLocalPosition { y: at.y - 1, ..at },
        )
        .map_err(debug)?;
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
    owner
        .refresh_quest_session(player.game_session_id, false)
        .await;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native gameplay")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let rewards = reward_callbacks::load()?;
    let callback = |key: &str| {
        rewards
            .iter()
            .find(|r| r.key.ends_with(key))
            .ok_or("Spike reward")
    };
    let tiers = ["upper", "middle", "lower"];
    let [upper, middle, lower] = tiers.map(|tier| callback(&format!("/l12-spike-{tier}-report")));
    let reports = [upper?, middle?, lower?];
    let commander = callback("/l12-cave-explorer-base")?;
    let fame = &reports[0]
        .state_ops
        .iter()
        .find(|op| op.track.ends_with("/spike_fame_points"))
        .ok_or("fame")?
        .track;

    let rules = &NpcRuleCatalog::runtime()
        .map_err(debug)?
        .programs()
        .iter()
        .find(|p| p.document.quest == reports[0].quest)
        .ok_or("Spike dialogue")?
        .document
        .rules;
    let mut agents = rules
        .iter()
        .filter(|r| r.key.ends_with("/undercover-report"))
        .map(|r| r.npc.as_str());
    let parcel = callback("/l12-spike-parcel-accept")?;
    let delivery = callback("/l12-spike-parcel-report")?;
    let trooper = &rewards
        .iter()
        .find(|r| r.quest == parcel.quest && r.npc_area.is_some() && r.key.contains("-parcel-"))
        .ok_or("outpost")?
        .npc;
    let keys = [
        reports[0].npc.as_str(),
        &reports[1].npc,
        &reports[2].npc,
        &commander.npc,
        trooper,
        agents.next().ok_or("agent")?,
        agents.next().ok_or("agent")?,
        agents.next().ok_or("agent")?,
    ];
    let [milly, bold, argery, commander, _, first, second, third] =
        super::classic_quests_fixtures::install_published(owner, player, keys, &placements(&keys)?)
            .await?;
    let mut command = 100;
    let mut next = || {
        command += 1;
        command
    };
    // Prepare only level, Premium, positions between contacts and encounters at their tier's bounds.
    for (i, npc) in [milly, bold, argery].into_iter().enumerate() {
        let tier = tiers[i];
        let report = reports[i];
        let accept = callback(&format!("/l12-spike-{tier}-accept"))?;
        let hunt = SPIKE_HUNTS
            .iter()
            .find(|r| r.phase_track == accept.storage[0].track)
            .ok_or("tier hunt")?;
        let (kills, goal) = hunt.counter.ok_or("hunt counter")?;
        let before = i64::try_from(i)?;
        super::qengine_outfit_stories_fixtures::earn_level(
            owner,
            player,
            owner.character,
            accept.minimum_level.ok_or("level")?,
        )
        .await?;
        // Dialogue level guards read the live state; the cast fixture starts at level 8.
        {
            let runtime = owner.runtime.lock().await;
            owner
                .states
                .spell_states
                .lock()
                .await
                .get_mut(
                    &runtime,
                    player.runtime_actor.ok_or("player")?,
                    player.game_session_id,
                )
                .ok_or("live character")?
                .facts
                .level = accept.minimum_level.ok_or("level")?;
        }
        approach(owner, player, npc).await?;
        for word in ["hi", "kill", "yes"] {
            assert_eq!(
                talk(owner, player, npc, next(), word).await?,
                NpcIntentDisposition::Ok,
                "{tier} {word}"
            );
        }
        assert_eq!(track(h, hunt.phase_track).await?, hunt.phase_before);
        assert_eq!(track(h, kills).await?, 0);
        let (x, y, floor) = hunt.minimum;
        for kill in 1..=goal {
            let target = super::creature_death_fixtures::queue_death_at(
                owner,
                player,
                hunt.creature,
                next(),
                None,
                Some(MovementLocalPosition { x, y, floor }),
            )
            .await?;
            super::creature_death_fixtures::drain_deaths(owner, player, &[target]).await?;
            assert_eq!(track(h, kills).await?, kill, "{tier}");
        }
        let earned = xp(h).await? + report.experience.ok_or("experience")?;
        for word in ["report", report.keywords[0].as_str()] {
            assert_eq!(
                talk(owner, player, npc, next(), word).await?,
                NpcIntentDisposition::Ok,
                "{tier} {word}"
            );
        }
        assert_eq!(track(h, hunt.phase_track).await?, 0);
        assert_eq!(track(h, kills).await?, 0);
        assert_eq!(track(h, fame).await?, before + 1);
        assert_eq!(xp(h).await?, earned);
        assert_eq!(
            talk(owner, player, npc, next(), "kill").await?,
            NpcIntentDisposition::Rejected
        );
        assert_eq!(track(h, fame).await?, before + 1);
        assert_eq!(xp(h).await?, earned);
        for word in ["report", report.keywords[0].as_str()] {
            let _ = talk(owner, player, npc, next(), word).await?;
        }
        assert_eq!(track(h, fame).await?, before + 1, "replayed report");
        assert_eq!(xp(h).await?, earned);
        if npc == bold {
            let nests = callback("/l12-spike-nests-accept")?;
            assert_eq!(
                talk(owner, player, npc, next(), "nests").await?,
                NpcIntentDisposition::Ok
            );
            let accepted =
                super::qengine_rewards_fixtures::talk_outcome(owner, player, npc, next(), "yes")
                    .await?;
            assert_eq!(accepted.disposition, NpcIntentDisposition::Ok);
            assert!(
                accepted
                    .conversation
                    .ok_or("nest assignment")?
                    .lines
                    .iter()
                    .any(|line| line.contains("eight monster nests"))
            );
            let phase = &nests.storage[0];
            assert_eq!(track(h, &phase.track).await?, phase.set);
            assert_eq!(
                talk(owner, player, npc, next(), "report").await?,
                NpcIntentDisposition::Ok
            );
            let premature =
                super::qengine_rewards_fixtures::talk_outcome(owner, player, npc, next(), "nests")
                    .await?;
            assert!(
                premature
                    .conversation
                    .ok_or("nest reminder")?
                    .lines
                    .iter()
                    .any(|line| line.contains("eight monster nests"))
            );
            assert_eq!(track(h, &phase.track).await?, phase.set);
            assert_eq!(track(h, fame).await?, before + 1);
            assert_eq!(xp(h).await?, earned);
        }
        let _ = talk(owner, player, npc, next(), "bye").await?;
    }

    let supplies = parcel.give.as_ref().ok_or("supplies")?;
    let item = supplies
        .item
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("supplies id")?
        .parse()?;
    let progress = &parcel.storage[0].track;
    for word in ["hi", "deliver", "yes", "bye"] {
        assert_eq!(
            talk(owner, player, argery, next(), word).await?,
            NpcIntentDisposition::Ok,
            "{word}"
        );
    }
    assert_eq!(track(h, progress).await?, 1);
    let quantity = super::qengine_voucher_stories_fixtures::quantity;
    assert_eq!(quantity(h, item).await?, i64::from(supplies.count));
    let contacts: Vec<_> = {
        let runtime = owner.runtime.lock().await;
        runtime
            .visible_entities()
            .npcs
            .into_iter()
            .filter(|n| runtime.npc_key(n.actor) == Some(trooper.as_str()))
            .map(|n| EntityRef {
                identity: n.actor.placement_identity(),
                generation: n.generation,
            })
            .collect()
    };
    for (index, npc) in contacts
        .into_iter()
        .take(usize::from(supplies.count))
        .enumerate()
    {
        approach(owner, player, npc).await?;
        for word in ["hi", "something"] {
            assert_eq!(
                talk(owner, player, npc, next(), word).await?,
                NpcIntentDisposition::Ok,
                "trooper {index} {word}"
            );
        }
        let delivered = i64::try_from(index)? + 1;
        let _ = talk(owner, player, npc, next(), "something").await?;
        assert_eq!(track(h, progress).await?, 1 + delivered);
        assert_eq!(
            quantity(h, item).await?,
            i64::from(supplies.count) - delivered
        );
        let _ = talk(owner, player, npc, next(), "bye").await?;
    }
    assert_eq!(track(h, progress).await?, delivery.storage[0].minimum);
    approach(owner, player, argery).await?;
    let earned = xp(h).await? + delivery.experience.ok_or("delivery XP")?;
    for word in ["hi", "report", "delivery"] {
        assert_eq!(
            talk(owner, player, argery, next(), word).await?,
            NpcIntentDisposition::Ok,
            "{word}"
        );
    }
    assert_eq!(track(h, progress).await?, 0);
    assert_eq!(track(h, fame).await?, 4);
    assert_eq!(xp(h).await?, earned);

    let report = rules
        .iter()
        .find(|r| r.key.ends_with("/lower-undercover-report"))
        .ok_or("undercover")?;
    let NpcRuleGuard::Storage {
        track: contacts,
        value: goal,
        ..
    } = &report.guards[0]
    else {
        return Err("contact guard".into());
    };
    for word in ["undercover", "yes", "bye"] {
        assert_eq!(
            talk(owner, player, argery, next(), word).await?,
            NpcIntentDisposition::Ok,
            "{word}"
        );
    }
    assert_eq!(track(h, contacts).await?, 0);
    for (i, npc) in [first, second, third].into_iter().enumerate() {
        approach(owner, player, npc).await?;
        assert_eq!(
            talk(owner, player, npc, next(), "hi").await?,
            NpcIntentDisposition::Ok
        );
        assert_eq!(track(h, contacts).await?, i64::try_from(i)? + 1);
        let _ = talk(owner, player, npc, next(), "bye").await?;
    }
    assert_eq!(track(h, contacts).await?, *goal);
    approach(owner, player, argery).await?;
    for word in ["hi", "report", "undercover", "bye"] {
        assert_eq!(
            talk(owner, player, argery, next(), word).await?,
            NpcIntentDisposition::Ok,
            "{word}"
        );
    }
    let amount = report
        .effects
        .iter()
        .find_map(|e| match e {
            NpcRuleEffect::Experience { amount } => Some(*amount),
            _ => None,
        })
        .ok_or("undercover XP")?;
    assert_eq!(xp(h).await?, earned + i64::try_from(amount)?);
    assert_eq!(track(h, contacts).await?, -1);
    assert_eq!(track(h, fame).await?, 5);
    approach(owner, player, commander).await?;
    assert_eq!(
        talk(owner, player, commander, next(), "hi").await?,
        NpcIntentDisposition::Ok
    );
    assert_eq!(
        talk(owner, player, commander, next(), "worthy").await?,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(track(h, fame).await?, 5);
    Ok(())
}
