//! Prepare a combat level and the approach below the western ramp. No quest state is seeded.
use super::blood_herb_quest_journey_fixtures::cell;
use super::desert_earned_route_fixtures::{step, walk_to_adjacent};
use super::explorer_brooch_journey_fixtures::{assert_at, chest, relog, rewards, use_expect};
use super::fixture::{Harness, debug, id};
use super::reward_journey_fixtures::{admit, assert_hidden_journal};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::foundation::{ChannelContentPin, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, NothingToUse, TooFar};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
    StepDirection::{SouthEast, West},
};
use std::sync::Arc;

const CLAIM: &str = "oteryn:reward-claim.kv.bloodherb";

#[test]
fn western_ramp_spider_and_dead_tree() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    use super::kill_reward_e2e_fixtures::scenario_thread::{
        LARGE_STACK_BYTES, run_async_with_stack,
    };
    run_async_with_stack(LARGE_STACK_BYTES, async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "blood_herb", false, false).await?;
        super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, async |h| play(h).await)
            .await?;
        println!("POSTGRES_CASE_COMPLETED western_ramp_spider_and_dead_tree");
        Ok(())
    })
}

fn local(at: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

async fn play(h: &Harness) -> TestResult {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content");
    let read = |path: &str| -> TestResult<serde_json::Value> {
        Ok(serde_json::from_slice(&std::fs::read(root.join(path))?)?)
    };
    let state = read("quests/missions/quest-state.json")?;
    let row = state["quests"]
        .as_array()
        .ok_or("quests")?
        .iter()
        .find(|q| q["transitions"][0]["source"]["claim"] == CLAIM)
        .ok_or("standalone claim")?;
    let quest = row["quest"].as_str().ok_or("quest")?;
    let track = row["tracks"][0]["key"].as_str().ok_or("track")?;
    let source_claims = read("interactions/reward_claims/reward-claims-00000-00099.json")?;
    let definition = source_claims["records"]
        .as_array()
        .ok_or("shipped reward records")?
        .iter()
        .find(|record| record["definition"]["identity"]["key"] == CLAIM)
        .ok_or("shipped reward definition")?;
    let placements = definition["definition"]["placements"]
        .as_array()
        .ok_or("reward placements")?;
    assert_eq!(placements.len(), 1);
    let source = &placements[0]["source_binding"]["project_position"];
    let tree = cell(
        u16::try_from(source["x"].as_u64().ok_or("reward x")?)?,
        u16::try_from(source["y"].as_u64().ok_or("reward y")?)?,
        -i8::try_from(source["z"].as_u64().ok_or("reward z")?)?,
    );

    assert_eq!(placements[0]["appearance_tibia_id"], 3634);
    assert_eq!(
        placements[0]["quest_transition"],
        row["transitions"][0]["key"]
    );
    // Approach and landing from the source B3 ramp, as in blood_herb_quest_journey.
    let approach = cell(32765, 31972, -8);
    let landing = cell(32763, 31972, -7);
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    assert!(loaded.catalogue().track(track).is_some());
    let log = load_embedded_quest_log(&loaded)?.content;
    let index = log.active().quests().iter().position(|q| q.key == quest);
    assert!(index.is_none_or(|i| !log.active().quests()[i].shown_in_quest_log));
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let world = super::source_world_crop::compiled_regions(
        cell(landing.x, tree.y, approach.floor),
        cell(tree.x, approach.y, tree.floor),
        approach,
        native,
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let start = local(approach);
    let frame = world.frame_binding_digest(world_id);
    let map = world.map_revision_digest();
    let (x, y, floor) = (start.x, start.y, start.floor);
    let entry = activation
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map,
            crate::content::NativeEntryStart { x, y, floor },
        )
        .ok_or("source bundle admission room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        activation.activation_sequence(),
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map,
        (x, y, floor),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        native.spell_book().clone(),
        8,
    )?;

    let spider_position = {
        let runtime = deps.runtime.get_mut();
        native.install_companion_policies(runtime).map_err(debug)?;
        let mut sources = world
            .activation_spawns(|key| {
                let policy = runtime.companion_policy(key).ok()?;
                Some((
                    u64::try_from(policy.maximum_health).ok()?,
                    policy.blocked_by_nearby_players,
                ))
            })
            .ok_or("source creature policies")?;

        for (points, _) in &mut sources {
            points.retain(|p| {
                p.creature == "oteryn:creature.giant_spider"
                    && p.position.2 == start.floor - 1
                    && (start.x..=i32::from(tree.x)).contains(&p.position.0)
                    && p.position.1.abs_diff(start.y) <= 3
            });
        }
        sources.retain(|(points, _)| !points.is_empty());
        let [(points, _)] = sources.as_slice() else {
            return Err("island spider spawn".into());
        };
        let [point] = points.as_slice() else {
            return Err("single spider".into());
        };
        let (x, y, floor) = point.position;
        assert_eq!(
            runtime
                .begin_activation_spawn_sources(sources)
                .map_err(debug)?,
            1
        );
        let realized = runtime.realize_activation_spawn_window(0).map_err(debug)?;
        assert_eq!((realized.realized, realized.remaining), (1, 0));

        MovementLocalPosition { x, y, floor }
    };
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    sqlx::query(
        "INSERT INTO game_control_scope_grants
         VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)",
    )
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "SELECT game_content_record_activation(
            encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3::text::numeric, NULL, $4, $5, $6
        )",
    )
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .bind(activation.activation_sequence().to_string())
    .bind(generation.identity().server_artifact_digest().as_slice())
    .bind(generation.identity().client_artifact_digest().as_slice())
    .bind(frame.as_slice())
    .execute(&h.pool)
    .await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&entry), Some(&entry));
    owner.test_step_wait_receipts = Some(true);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);

    let mut admitted = deps.admitted;
    let capabilities = [
        4,
        6,
        oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
        CAPABILITY_PACED_MOVEMENT_V1,
        15,
        16,
        oteryn_protocol_oteryn::attack::CAPABILITY_ATTACK_V1,
        18,
        CAPABILITY_DIAGONAL_MOVEMENT_V1,
    ];
    let selected = SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
        .ok_or("journey capabilities")?;
    assert_eq!(selected.as_slice(), capabilities);

    admitted.continuity.selected_capabilities = selected;
    admit(&owner, &mut admitted, &request).await?;
    super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, 250).await?;
    let target = chest(&owner, CLAIM)?;
    let check =
        async |player: &AdmittedSession, done| assert_progress(h, player, quest, track, done).await;
    check(&admitted, false).await?;
    // A different floor prevents the wire's automatic walk from completing the use.
    assert_at(&owner, &admitted, approach).await?;
    use_expect(&mut owner, &mut admitted, &target, TooFar).await?;
    check(&admitted, false).await?;
    assert!(rewards(h, &admitted).await?.is_empty());
    step(&mut owner, &mut admitted, West).await?;
    assert_at(&owner, &admitted, landing).await?;
    check(&admitted, false).await?;
    // Skirt the return ramp east of the landing before planning a flat walk.
    step(&mut owner, &mut admitted, SouthEast).await?;
    walk_to_adjacent(&mut owner, &mut admitted, spider_position).await?;
    kill_spider(&mut owner, &mut admitted).await?;
    check(&admitted, false).await?;
    let path = walk_to_adjacent(&mut owner, &mut admitted, local(tree)).await?;
    let last = path
        .last()
        .ok_or("expected a walk from the spider to the tree")?;
    let saved = cell(u16::try_from(last.x)?, u16::try_from(last.y)?, tree.floor);
    assert_hidden_journal(&owner, &mut admitted, index).await?;
    check(&admitted, false).await?;
    use_expect(&mut owner, &mut admitted, &target, Committed).await?;
    check(&admitted, true).await?;
    let minted = rewards(h, &admitted).await?;
    let [(claim, item, count, key, _)] = minted.as_slice() else {
        return Err("one Blood Herb mint".into());
    };
    // Crystal 201189f8 data-global/startup/tables/chest.lua:1431-1438.
    assert_eq!(
        (claim.as_str(), item.as_str(), *count, *key),
        (CLAIM, "oteryn:item.tibia.i3734", 1, None)
    );
    assert_hidden_journal(&owner, &mut admitted, index).await?;
    // The combat journey helper advances the fixture clock past the fight lock
    // and checks the saved position and successor lease on fresh admission.
    admitted = relog(&mut owner, h, admitted, saved).await?;
    check(&admitted, true).await?;
    assert_hidden_journal(&owner, &mut admitted, index).await?;
    assert_eq!(rewards(h, &admitted).await?, minted);
    use_expect(&mut owner, &mut admitted, &target, NothingToUse).await?;
    check(&admitted, true).await?;
    assert_eq!(rewards(h, &admitted).await?, minted);
    use super::qengine_rewards_fixtures::talk_outcome;
    use oteryn_gameplay_world_change::{daily::roll_calendar, rules::Catalogue};
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::{Ok as Accepted, Rejected};
    let world = admitted.world_id;
    let calendar = Catalogue::embedded().map_err(debug)?;
    let rule = calendar
        .definitions()
        .iter()
        .find(|r| r.key == "bored")
        .ok_or("Bored rule")?;
    let epoch = (1..1000)
        .find(|&e| {
            !rule.selected(
                world.as_bytes(),
                e,
                1,
                1,
                &roll_calendar(world.as_bytes(), e, 1, 1),
            )
        })
        .ok_or("ordinary day")?;
    super::world_journey_day::publish(h, world, epoch).await?;
    assert!(!h.root.world_change_active(world, "bored").await?);
    owner.reset_epoch = epoch;
    owner.admit_quest_session(&admitted).await;
    let [wyda] =
        super::classic_quests_fixtures::install(&owner, &admitted, ["oteryn:npc.wyda"]).await?;
    for (id, word, expected) in [
        (1, "hi", Accepted),
        (2, "mission", Accepted),
        (3, "blood herb", Accepted),
        (4, "no", Accepted),
        (5, "bloodherb", Accepted),
        (6, "yes", Accepted),
        (7, "blood herb", Accepted),
        (8, "yes", Rejected),
    ] {
        let reply = talk_outcome(&mut owner, &mut admitted, wyda, id, word).await?;
        assert_eq!(reply.disposition, expected, "{id} {word}");
        if id >= 4 {
            let counts: (i64, i64, i64) = sqlx::query_as(
                "SELECT count(*) FILTER (WHERE definition_production_key='oteryn:item.tibia.i3734'),
                        count(*) FILTER (WHERE definition_production_key='oteryn:item.tibia.i3454'),
                        count(*) FILTER (WHERE definition_production_key='oteryn:item.tibia.i12617')
                   FROM game_item_instances WHERE lifecycle=1",
            ).fetch_one(&h.pool).await?;
            assert_eq!(counts, if id < 6 { (1, 0, 0) } else { (0, 1, 0) });
        }
    }
    let receipts: (i64, i64) = sqlx::query_as(
        "SELECT count(*), (SELECT count(*) FROM game_character_event_quest_progress
             WHERE transition_key=$1) FROM game_quest_reward_sources
         WHERE transition_key=$1 AND plan #>> '{weighted_outcome,inactive}'='true'",
    )
    .bind("oteryn:quest-reward/r4-d06-bored-wyda-herb-exchange")
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, (1, 0));
    Ok(())
}

async fn kill_spider(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::kill_reward::DrainOutcome;
    use oteryn_protocol_oteryn::attack::{
        COMMAND_TYPE_ATTACK_TARGET_INTENT, encode_attack_target_intent,
    };
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
    let spider = {
        let runtime = owner.runtime.lock().await;
        runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|row| {
                runtime.matches_live_creature_identity(row.actor, b"oteryn:creature.giant_spider")
            })
            .ok_or("live island spider")?
    };
    let target = EntityRef {
        identity: spider.actor.placement_identity(),
        generation: spider.generation,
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
        "source spider must die to normal player swings"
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

async fn assert_progress(
    h: &Harness,
    admitted: &AdmittedSession,
    quest: &str,
    track: &str,
    completed: bool,
) -> TestResult {
    let character = admitted.item_fence.ok_or("item fence")?.character_id;
    let (track, states, completions, claims, mints): (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT
           coalesce((SELECT value FROM game_character_quest_tracks WHERE character_id=$1::uuid AND track_key=$2),0),
           (SELECT count(*) FROM game_character_quest_states WHERE character_id=$1::uuid AND quest_key=$3 AND completed_character_revision IS NOT NULL),
           (SELECT count(*) FROM game_character_quest_receipts WHERE character_id=$1::uuid AND quest_key=$3 AND completes),
           (SELECT count(*) FROM game_reward_claims WHERE character_id=$1::uuid AND claim_production_key=$4),
           (SELECT count(*) FROM game_reward_claim_mint_receipts)",
    )
    .bind(crate::gameplay_transport::canonical_uuid(character.as_bytes()))
    .bind(track)
    .bind(quest)
    .bind(CLAIM)
    .fetch_one(&h.pool)
    .await?;
    let expected = i64::from(completed);
    assert_eq!([track, states, completions, claims, mints], [expected; 5]);
    Ok(())
}
