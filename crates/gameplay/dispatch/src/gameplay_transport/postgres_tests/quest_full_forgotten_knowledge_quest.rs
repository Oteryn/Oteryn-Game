//! Fandom Forgotten Knowledge Quest/Spoiler through the final shrine. Premium, purchased
//! supplies, travel between rooms and the replica spawns are prepared.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quests_fixtures::{install, talk},
    fixture::{Harness, debug, id},
    quest_world_callbacks_fixtures as world,
    questpc7_ferumbras_fixtures::{guardian, step, use_at, value, walk},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, OwnerDamageCommand,
};
use crate::gameplay_transport::{
    SeamRooms,
    connection::FreshAdmissionAuthority,
    encounter_phases,
    kill_reward::{DrainOutcome, KillSink, record_creature_kill},
};
use oteryn_gameplay_quests::quest::{
    death_objectives, source_deaths,
    world_callbacks::{Callback, EncounterPhase, Offering, Position},
};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial::StepDirection};
use std::{sync::Arc, time::Instant};

const SHRINE: Position = Position {
    x: 32788,
    y: 32831,
    floor: -14,
};
const BESIDE: Position = Position {
    y: SHRINE.y + 1,
    ..SHRINE
};

#[path = "support/forgotten_knowledge/rooms.rs"]
mod rooms;

fn entrance() -> TestResult<Callback> {
    world::callback("forgotten-knowledge/portal-violet-entry")
}

#[test]
fn albinius_to_lloyd() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "forgotten-knowledge-energy";
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            world::scenario::quest_npc_scenario(
                entrance()?.selector.position.ok_or("portal")?,
                None,
                true,
                64,
                |o, a, h| Box::pin(play(o, a, h)),
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

// Use the expedition's physical tiles with the actual Albinius portal as entry.
async fn temple_world(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
) -> TestResult {
    let callback = entrance()?;
    let trigger = callback.selector.position.ok_or("energy entry")?;
    let start = world::local(Position {
        x: trigger.x - 1,
        ..trigger
    });
    // Native definitions supply unplaced lever states and the timed gate.
    let generation = owner.active_generation.ok_or("generation")?;
    let mut objects = super::questpc7_forgotten_story_fixtures::objects()?;
    objects.extend([(SHRINE, 25101), (BESIDE, 100)]);
    rooms::objects(&mut objects)?;
    let map = world::world_with_links(
        &callback,
        trigger,
        callback.selector.appearance.unwrap_or(100),
        1,
        &objects,
        &[],
        Some((
            generation.native_gameplay().ok_or("native")?,
            &super::questpc7_forgotten_story_fixtures::native_items(),
        )),
        &[],
        &rooms::LINKS,
    )?;
    let (_, activated) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        a.world_id,
        "content-1",
    )?;
    assert_eq!(
        generation.identity().server_artifact_digest(),
        activated.identity().server_artifact_digest()
    );
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activated.frame_binding().digest();
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("temple room")?;
    let pin = ChannelContentPin::from_activation(
        a.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        a.world_id,
        a.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(a.game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    assert_eq!(Some(actor), a.runtime_actor);
    runtime
        .initialize_pinned_test_position(actor, start)
        .map_err(debug)?;
    owner.rooms = SeamRooms::owned(Arc::new(room), false);
    owner.movement_cells = Arc::new(cells).into();
    *owner.runtime.lock().await = runtime;
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    temple_world(owner, a).await?;
    let version: String = sqlx::query_scalar("SHOW server_version")
        .fetch_one(&h.pool)
        .await?;
    eprintln!("FORGOTTEN_KNOWLEDGE POSTGRES_STARTED version={version}");
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, a).await?;
    let mut selected = a.continuity.selected_capabilities.as_slice().to_vec();
    selected.extend([
        3,
        4,
        6,
        11,
        12,
        14,
        15,
        18,
        oteryn_protocol_oteryn::imbuement::CAPABILITY_IMBUE_V1,
    ]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    a.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("native capabilities")?;
    let entry = entrance()?;
    let trigger = entry.selector.position.ok_or("energy portal")?;
    let position = Position {
        x: trigger.x - 1,
        ..trigger
    };
    let rules: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/dialogues/quest-rules-supplemental/questpc2-albinius.json"
    )))?;
    let rows = rules["rules"].as_array().ok_or("rules")?;
    let rule = |name: &str| {
        rows.iter()
            .find(|r| {
                r["key"]
                    .as_str()
                    .is_some_and(|k| k.ends_with(&format!("/{name}")))
            })
            .ok_or("Albinius rule")
    };
    let [npc] = install(
        owner,
        a,
        [rule("contribute")?["npc"].as_str().ok_or("Albinius")?],
    )
    .await?;
    talk(owner, a, npc, 35000, "hi").await?;
    for (i, (name, request, refusal)) in [
        ("contribute", "temple yes", "already"),
        ("energy-accept", "energy portal yes", "energy-already"),
    ]
    .into_iter()
    .enumerate()
    {
        let payment = rule(name)?;
        let item = payment["effects"][0]["item"].as_str().ok_or("item")?;
        let count = u16::try_from(payment["effects"][0]["count"].as_u64().ok_or("count")?)?;
        let track = payment["effects"][1]["track"].as_str().ok_or("track")?;
        let fence = owner
            .current_quest_fence(a.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        world::input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position,
                item: item.into(),
                count: count * 2,
            },
            9200 + u64::try_from(i)?,
            true,
        )
        .await?;
        let command = 35002 + u64::try_from(i)? * 2;
        if i == 0 {
            let early = talk(owner, a, npc, 35001, "energy portal yes").await?;
            assert_eq!(
                early,
                vec![
                    rule("energy-prerequisite")?["reply"][0]
                        .as_str()
                        .ok_or("prerequisite")?
                ]
            );
        }
        let reply = talk(owner, a, npc, command, request).await?;
        assert_eq!(
            reply.last().map(String::as_str),
            payment["reply"][0].as_str()
        );
        assert_eq!(value(owner, a, track).await?, 1);
        assert_eq!(carried(h, item).await?, i64::from(count));
        let replay = talk(owner, a, npc, command + 1, "yes").await?;
        assert_eq!(
            replay,
            vec![rule(refusal)?["reply"][0].as_str().ok_or("refusal")?]
        );
        assert_eq!(value(owner, a, track).await?, 1);
        assert_eq!(carried(h, item).await?, i64::from(count));
    }
    owner.refresh_quest_session(a.game_session_id, false).await;
    step(owner, a, StepDirection::East).await?;
    at(owner, a, entry.teleport.ok_or("Replica Dungeon")?).await?;
    let rows = oteryn_gameplay_quests::quest::world_callbacks::load()?;
    energy(owner, a, h, &rows).await?;
    rooms::expedition(owner, a, h).await
}

fn callback<'a>(rows: &'a [Callback], name: &str) -> TestResult<&'a Callback> {
    rows.iter()
        .find(|c| c.key == format!("oteryn:quest-callback/questpc7-forgotten-{name}"))
        .ok_or_else(|| format!("missing native Forgotten interaction {name}").into())
}

async fn carried(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.definition_production_key=$2").bind(id(41).as_slice()).bind(item).fetch_one(&h.pool).await?)
}

async fn at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    p: Position,
) -> TestResult {
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(a.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position(),
        world::local(p),
        "exact native destination"
    );
    Ok(())
}

async fn click(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    c: &Callback,
) -> TestResult<UseDisposition> {
    use_at(
        owner,
        a,
        c.selector.position.ok_or("position")?,
        c.selector.appearance.ok_or("appearance")?,
    )
    .await
}

async fn passage(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    c: &Callback,
) -> TestResult {
    walk(owner, a, c.selector.position.ok_or("position")?).await?;
    at(owner, a, c.teleport.ok_or("teleport")?).await
}

// The test sets only physical placement. USE, STEP, the boss state machine
// and all damage receipts use their ordinary owners.
async fn position_fixture(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    position: Position,
) -> TestResult {
    let actor = a.runtime_actor.ok_or("actor")?;
    let map = owner.bundle_map().ok_or("map")?;
    let mut runtime = owner.runtime.lock().await;
    let expected = runtime.read_movement_actor_position(actor).map_err(debug)?;
    let closed = crate::map::floor::BundleDoors(&map.facts);
    let proof = crate::map::floor::prepare_quest_encounter_ejection(
        &runtime,
        owner.movement_cells(),
        actor,
        a.game_session_id,
        expected,
        world::local(position),
        &closed,
    )
    .map_err(debug)?;
    runtime
        .commit_quest_relocation(vec![proof], || true)
        .map_err(debug)?;
    Ok(())
}

async fn source_damage(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    target: ExactActorRef,
    creature: &str,
    sequence: u64,
    terminal: bool,
) -> TestResult {
    let queue = owner.states.attack.lock().await.kills().clone();
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native")?;
    let observed = owner.owner_now();
    let now = observed.get() / 1000;
    {
        let mut runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let player = a.runtime_actor.ok_or("player")?;
        let lease = runtime
            .bound_attacker_lease(player, a.game_session_id)
            .map_err(debug)?;
        let health = runtime.companion_snapshot(target).map_err(debug)?.health;
        let hit = runtime
            .borrow_exact_actor_commit_at_us(observed.get())
            .commit_swing_damage_for_bound_attacker(
                target,
                player,
                CommandRef::new(a.game_session_id, CommandId::new(sequence).map_err(debug)?),
                1,
                OwnerDamageCommand {
                    target: creature.as_bytes(),
                    occurrence: a.game_session_id.as_bytes(),
                    binding: b"forgotten-native-encounter",
                    damage: health,
                },
            )
            .map_err(debug)?;
        assert_eq!(hit.health_after == 0, terminal);
        if terminal {
            for _ in 0..2 {
                record_creature_kill(
                    &mut runtime,
                    KillSink {
                        prey: Some(&states),
                        activity: &[],
                        queue: &queue,
                        rewards: native.reward_table(),
                        charms: None,
                    },
                    target,
                    crate::combat::CapturedRewardPrincipal {
                        character: lease.character_id(),
                        lease_generation: lease.generation(),
                        session: a.game_session_id,
                        actor: player,
                    },
                    now,
                    Some(observed),
                );
            }
        } else {
            assert!(
                runtime
                    .borrow_combat_death()
                    .committed_lethal_receipt(target)
                    .is_err()
            );
            encounter_phases::tick(&mut runtime, &states, observed.get());
        }
    }
    if owner
        .runtime
        .lock()
        .await
        .has_pending_source_creature_deaths()
    {
        owner.root.await_ready().await?;
        owner
            .drive_head_source_death_durable()
            .await
            .map_err(debug)?;
        assert!(
            !owner
                .runtime
                .lock()
                .await
                .has_pending_source_creature_deaths(),
            "source death {creature}"
        );
    }
    if queue.has_session(a.game_session_id) {
        assert_eq!(
            owner.drain_kill_rewards(a.game_session_id).await,
            DrainOutcome::Drained
        );
    }
    Ok(())
}

async fn lloyd_deadline(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT available_at FROM game_character_boss_cooldowns WHERE character_id=encode($1,'hex')::uuid AND boss_key='oteryn:boss.lloyd'")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn energy(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    rows: &[Callback],
) -> TestResult {
    position_fixture(owner, a, BESIDE).await?;
    assert_ne!(
        use_at(owner, a, SHRINE, 25101).await?,
        UseDisposition::Committed
    );
    let portal = callback(rows, "replica-portal")?;
    let gate = death_objectives::shared()
        .map_err(debug)?
        .iter()
        .find(|gate| gate.entry == portal.key)
        .ok_or("shared death plan")?;
    let entry = portal.selector.position.ok_or("portal position")?;
    let approach = Position {
        y: entry.y + 1,
        ..entry
    };
    position_fixture(owner, a, approach).await?;
    step(owner, a, StepDirection::North).await?;
    at(owner, a, approach).await?;
    let mut sequence = 5000;
    let mut counters = Vec::new();

    for (side, name) in ["replica-diamond", "replica-golden"]
        .into_iter()
        .enumerate()
    {
        let switch = callback(rows, name)?;
        let at = switch.selector.position.ok_or("mechanism")?;
        position_fixture(owner, a, Position { y: at.y + 1, ..at }).await?;
        assert_eq!(click(owner, a, switch).await?, UseDisposition::Committed);
        let credit = source_deaths::rules()?
            .iter()
            .filter(|r| r.creature == gate.creatures[side])
            .flat_map(|r| &r.effects)
            .find(|effect| effect.add == Some(1))
            .ok_or("replica credit")?;
        counters.push(&credit.track);
        for _ in 0..gate.required {
            sequence += 1;
            let target = {
                let mut runtime = owner.runtime.lock().await;
                let pin = runtime.content_pin().clone();
                runtime
                    .realize_native_qualification_spawn_for_source(
                        u16::try_from(sequence)?,
                        pin,
                        &gate.creatures[side],
                        world::local(approach),
                    )
                    .map_err(debug)?
                    .actor
            };
            source_damage(owner, a, target, &gate.creatures[side], sequence, true).await?;
        }
        assert_eq!(
            value(owner, a, &credit.track).await?,
            i64::from(gate.required)
        );
        let map = owner.bundle_map().ok_or("map")?;
        use crate::map::view::{EntrySource, MapFacts};
        let portal_id = map
            .facts
            .movement_items(crate::map::overlay::TilePos {
                x: entry.x,
                y: entry.y,
                floor: entry.floor,
            })
            .into_iter()
            .find_map(|entry| match entry.source {
                EntrySource::Added(id) if entry.facts.appearance_id == gate.appearance => {
                    Some(id.get())
                }
                _ => None,
            });
        assert_eq!(
            portal_id.and_then(|id| map.facts.action_at(id)),
            (side + 1 == gate.creatures.len()).then_some(gate.action)
        );
    }
    owner.refresh_quest_session(a.game_session_id, false).await;
    position_fixture(owner, a, approach).await?;
    passage(owner, a, portal).await?;

    let lever = callback(rows, "lloyd-lever")?;
    let encounter = lever.effects.encounter.as_ref().ok_or("encounter")?;
    let Some(EncounterPhase::Rebirth(phase)) = &encounter.phase else {
        return Err("rebirth phase".into());
    };
    let station = encounter.players.first().ok_or("first station")?;
    position_fixture(owner, a, station.from).await?;
    // A boss phase admits only members whose party projection is known. The live first
    // entry and vitals cadence publish it; this fixture's short connections never do.
    owner.refresh_quest_session(a.game_session_id, false).await;
    assert!(
        owner
            .refresh_source_party_presence(a.runtime_actor.ok_or("player")?, a.game_session_id)
            .await
    );
    let position = lever.selector.position.ok_or("Lloyd lever")?;
    let [off, on] = lever.lever.ok_or("lever pair")?;
    assert_eq!(
        use_at(owner, a, position, on).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_at(owner, a, position, off).await?,
        UseDisposition::Committed
    );
    at(owner, a, station.to).await?;
    let boss = guardian(owner, encounter.monsters[0].position)
        .await?
        .ok_or("Lloyd")?;
    for (slot, companion) in encounter.monsters.iter().skip(1).enumerate() {
        sequence += 1;
        source_damage(owner, a, boss, &phase.boss, sequence, false).await?;
        let prism = guardian(owner, companion.position)
            .await?
            .ok_or("current prism")?;
        sequence += 1;
        source_damage(
            owner,
            a,
            prism,
            &phase.vulnerable_forms[slot],
            sequence,
            true,
        )
        .await?;
        {
            let mut runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            encounter_phases::tick(&mut runtime, &states, owner.owner_now().get());
        }
    }

    let kill = source_deaths::rules()?
        .iter()
        .find(|r| r.creature == phase.boss && r.transition.ends_with("/lloyd"))
        .ok_or("Lloyd kill")?;
    let track = &kill.effects.first().ok_or("Lloyd reward")?.track;
    assert_ne!(value(owner, a, track).await?, 1);
    sequence += 1;
    owner.refresh_quest_session(a.game_session_id, false).await;
    assert!(
        owner
            .refresh_source_party_presence(a.runtime_actor.ok_or("player")?, a.game_session_id)
            .await
    );
    let before: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
            .fetch_one(&h.pool)
            .await?;
    assert!(
        lloyd_deadline(h).await? <= before,
        "entry only checks the cooldown"
    );
    source_damage(owner, a, boss, &phase.boss, sequence, true).await?;
    let deadline = lloyd_deadline(h).await?;
    assert!(deadline >= before + 72_000_000);
    for counter in &counters {
        assert_eq!(value(owner, a, counter).await?, 0);
    }
    position_fixture(owner, a, approach).await?;
    step(owner, a, StepDirection::North).await?;
    at(owner, a, approach).await?;

    assert_eq!(value(owner, a, track).await?, 1);
    let learned = track.replace("_killed", "_learned");
    position_fixture(owner, a, BESIDE).await?;
    assert_ne!(value(owner, a, &learned).await?, 1);
    assert_eq!(
        use_at(owner, a, SHRINE, 25101).await?,
        UseDisposition::Committed
    );
    assert_eq!(value(owner, a, &learned).await?, 1);
    assert_ne!(
        use_at(owner, a, SHRINE, 25101).await?,
        UseDisposition::Committed
    );
    assert_eq!(value(owner, a, &learned).await?, 1);
    assert_eq!(lloyd_deadline(h).await?, deadline);
    for counter in counters {
        assert_eq!(value(owner, a, counter).await?, 0);
    }
    let knowledge: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/imbuement-unlocks.json"
    )))?;
    let reward = knowledge["rules"]
        .as_array()
        .ok_or("unlock rules")?
        .iter()
        .find(|r| r["track"] == learned.as_str())
        .ok_or("Lloyd imbuements")?;
    // Cloud Fabric, Electrify, Swiftness and Punch share this permanent proof.
    assert_eq!(reward["families"], serde_json::json!([5, 10, 17, 24]));
    Ok(())
}
