//! One admitted character, native B3 tiles and the shipped Realm callbacks.
use super::explorer_society_journey_fixtures::relocate;
use super::fixture::{Harness, debug, id};
use super::l6_world_pickups_fixtures::{NativeCrop, native_scene_without};
use super::quest_world_callbacks_fixtures::{input_item, local};
use super::questpc8_authored_programmes_fixtures::{object_target, step, use_target};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::map::{
    overlay::TilePos,
    view::{MapFacts, placement_key},
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    world_callbacks::{Callback, Offering, Position},
};
use oteryn_protocol_oteryn::{
    world_object::UseDisposition::{Committed, Rejected},
    world_spatial::StepDirection::{East, North},
};
use std::{sync::Arc, time::Instant};

#[test]
fn chayenne_realm_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "chayenne_realm",
        256 << 20,
        || {
            super::fixture::run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "chayenne_realm", false, false)
                    .await?;
                let result = scenario(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED chayenne_realm duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn at(cb: &Callback) -> TestResult<Position> {
    cb.selector.position.ok_or_else(|| "Realm selector".into())
}
fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}
fn west(p: Position) -> Position {
    Position { x: p.x - 1, ..p }
}
fn crop(bytes: &'static [u8], p: Position, q: Position) -> NativeCrop {
    NativeCrop {
        bytes,
        region: (p.floor.unsigned_abs(), p.x / 256, p.y / 256),
        bounds: (
            p.x.min(q.x) - 1,
            p.y.min(q.y) - 1,
            p.x.max(q.x) + 2,
            p.y.max(q.y) + 2,
        ),
        start: (p.x - 1, p.y),
        expected: vec![],
    }
}

async fn scenario(h: &Harness) -> TestResult {
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load_for(loaded.catalogue())?;
    let find = |suffix: &str| {
        callbacks
            .iter()
            .find(|cb| cb.key.ends_with(suffix))
            .ok_or("Realm callback")
    };
    let book = find("m07/realm-draconia-book")?;
    let fire = find("m07/realm-begin")?;
    let plate = find("m07/realm-plate")?;
    let lever = find("m07/realm-trial")?;
    let entry = find("m07/realm-entry")?;
    let reward = find("m07/realm-reward")?;
    let exit = find("m07/realm-exit")?;
    let wall = lever.passages[0].position;
    let arrival = entry.teleport.ok_or("realm landing")?;
    let return_to = exit.teleport.ok_or("exit landing")?;
    // The expertise gate is a map door (AID 1040), one floor below the corpse.
    let gate = Position {
        x: 32826,
        y: 31496,
        floor: -7,
    };
    let fresh = prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, content_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("native generation")?;
    let native = generation.native_gameplay().ok_or("native items")?;
    macro_rules! region {
        ($name:literal) => {
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-",
                $name,
                ".b3"
            ))
        };
    }
    let world = native_scene_without(
        native,
        vec![
            crop(region!("z00-x128-y123"), at(book)?, at(book)?),
            crop(
                region!("z03-x129-y127"),
                at(lever)?,
                Position {
                    x: wall.x,
                    ..at(entry)?
                },
            ),
            crop(region!("z08-x128-y122"), arrival, arrival),
            crop(region!("z07-x128-y123"), at(exit)?, gate),
            crop(region!("z06-x128-y123"), at(reward)?, at(reward)?),
            crop(region!("z06-x129-y127"), return_to, return_to),
        ],
        &[lever.lever.ok_or("switch")?[1], 9864],
        &[16007],
    )?;
    let cells = world
        .movement_cells(content_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = content_pin.frame_binding().digest();
    let start = local(west(at(book)?));
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        32,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.admitted.runtime_actor = Some(deps.actor);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    super::tutorial_vitals_fixture::publish_native_activation(h, &content_pin).await?;
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("current quest fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    admitted.item_fence = Some(fence.item_fence());
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;

    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[3, 4, 6, 11, 15, 18],
        )
        .ok_or("USE capabilities")?;
    owner.admit_progression_session(&mut admitted).await;
    let level = entry.minimum_level.ok_or("entry level")?;
    use crate::gameplay_transport::spell_character_facts::{
        CastFactsLoad, load_character_cast_facts,
    };
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, level)
        .await?;
    let facts = match load_character_cast_facts(&h.root, &authority, fence.character_id).await {
        CastFactsLoad::Ready { facts, .. } | CastFactsLoad::NoVocation { facts, .. } => facts,
        CastFactsLoad::Unavailable => return Err("entry-level cast facts unavailable".into()),
    };
    assert_eq!(facts.level, level);
    let runtime = owner.runtime.lock().await;
    owner
        .states
        .spell_states
        .lock()
        .await
        .initialize(
            &runtime,
            deps.actor,
            admitted.game_session_id,
            facts,
            (0, 0),
            owner.owner_now(),
        )
        .ok_or("entry-level vitals")?;
    drop(runtime);
    owner.admit_quest_session(&admitted).await;
    assert!(owner.track_restored(
        admitted.game_session_id,
        deps.actor,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        fence
    ));
    let a = &mut admitted;
    let o = &mut owner;
    let checkpoint = async |o: &ComposedFreshAdmission<'_, '_, '_>, cb: &Callback| -> TestResult {
        let state = o
            .root
            .read_character_quest_state(o.character, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(cb.quest, book.quest);
        assert_eq!(
            state.tracks().get(&cb.storage[0].track).copied(),
            Some(cb.storage[0].set)
        );
        assert_eq!(
            state.states().get(&book.quest).is_some_and(|q| q.completed),
            cb.key == reward.key
        );
        Ok(())
    };
    // Entry checks the Draconia chest record, independently of carried items.
    let portal = loaded
        .catalogue()
        .transition(&entry.key)
        .ok_or("Realm entry")?;
    let before = o
        .root
        .read_character_quest_state(o.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert!(matches!(
        loaded.catalogue().evaluate(portal, before.tracks(), 0),
        Err(oteryn_gameplay_quests::quest::QuestRefusal::StageMismatch)
    ));
    // The CQ07 helper checks the exact written book, quantity, receipt and replay.
    super::cq07_source_rewards::exercise(o, a, h, book).await?;
    checkpoint(o, book).await?;
    let after = o
        .root
        .read_character_quest_state(o.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert!(
        loaded
            .catalogue()
            .evaluate(portal, after.tracks(), 0)
            .is_ok()
    );
    relocate(o, a, west(at(fire)?)).await?;
    let key = &entry.present[0];
    let rune = fire.item_on_target.as_ref().ok_or("Destroy Field")?;
    for (item, count, n) in [(&key.item, key.count, 81), (&rune.item, rune.count, 82)] {
        input_item(
            o,
            fence.item_fence(),
            &Offering {
                position: at(fire)?,
                item: item.clone(),
                count,
            },
            n,
            true,
        )
        .await?;
    }
    let switch = object_target(o, tile(at(lever)?), 3)?;
    assert_eq!(
        use_target(o, a, a.continuity.next_command_id, &switch).await?,
        Rejected,
        "stone still covers the lever"
    );
    clear_lair(o, a, lever).await?;
    let field = fire
        .selector
        .native
        .as_ref()
        .ok_or("fire placement")?
        .ordinal;
    assert_eq!(
        super::tibia_tales_fixtures::use_tool_at(o, a, at(fire)?, field, 3148).await?,
        Committed
    );
    checkpoint(o, fire).await?;
    let hidden =
        |o: &ComposedFreshAdmission<'_, '_, '_>, p: Position, ordinal| -> TestResult<bool> {
            Ok(o.bundle_map()
                .ok_or("map")?
                .facts
                .base_hidden(placement_key(tile(p), ordinal).ok_or("placement")?))
        };
    assert!(hidden(o, at(fire)?, field)?);
    let rock = plate.passages[0].position;
    assert!(!hidden(o, rock, 1)?);
    step(o, a, a.continuity.next_command_id, East).await?;
    assert!(hidden(o, rock, 1)?);
    assert!(!hidden(o, wall, 1)?);
    assert_eq!(
        use_target(o, a, a.continuity.next_command_id, &switch).await?,
        Committed
    );
    checkpoint(o, lever).await?;
    assert!(hidden(o, wall, 1)?);
    let path = super::desert_earned_route_fixtures::walk_to(o, a, west(at(entry)?)).await?;
    assert!(path.contains(&local(wall)));
    step(o, a, a.continuity.next_command_id, East).await?;
    assert_eq!(
        super::full_world_support::position(o, deps.actor).await?,
        local(arrival)
    );
    checkpoint(o, entry).await?;
    relocate(
        o,
        a,
        Position {
            y: gate.y + 1,
            ..gate
        },
    )
    .await?;
    let door = object_target(o, tile(gate), 1)?;
    assert_eq!(
        use_target(o, a, a.continuity.next_command_id, &door).await?,
        Committed
    );
    let entered = super::full_world_support::position(o, deps.actor).await? == local(gate);
    let through = super::desert_earned_route_fixtures::walk_to(
        o,
        a,
        Position {
            y: gate.y - 1,
            ..gate
        },
    )
    .await?;
    assert!(entered || through.contains(&local(gate)));
    relocate(o, a, west(at(reward)?)).await?;
    claim(o, a, h, reward).await?;
    checkpoint(o, reward).await?;
    relocate(
        o,
        a,
        Position {
            y: at(exit)?.y + 1,
            ..at(exit)?
        },
    )
    .await?;
    step(o, a, a.continuity.next_command_id, North).await?;
    assert_eq!(
        super::full_world_support::position(o, deps.actor).await?,
        local(return_to)
    );
    let retained:i64=sqlx::query_scalar("SELECT sum(i.quantity)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE i.definition_production_key=$1 AND i.lifecycle=1").bind(&key.item).fetch_one(&h.pool).await?;
    assert_eq!(retained, i64::from(key.count));
    Ok(())
}

// Use the live census, not a kill counter. Read every matching spawn from the world shards.
async fn clear_lair(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    lever: &Callback,
) -> TestResult {
    let area = lever.effects.clear_area.as_ref().ok_or("lair")?;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let index: serde_json::Value = serde_json::from_slice(&std::fs::read(
        root.join("content/world/spawns/index.json"),
    )?)?;
    let mut targets = vec![];
    for path in index["shards"].as_array().ok_or("spawn shards")? {
        let data: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join(path.as_str().ok_or("shard")?))?)?;
        for row in data["records"].as_array().ok_or("spawns")? {
            for spawn in row["declaration"]["points"].as_array().ok_or("points")? {
                let Some(creature) = area.creatures.iter().find(|k| spawn["creature"] == **k)
                else {
                    continue;
                };
                let mut p: Position = serde_json::from_value(spawn["cell"].clone())?;
                p.floor = -p.floor;
                if area.contains(p) {
                    targets.push((p, creature));
                }
            }
        }
    }
    targets.sort_by_key(|(p, _)| p.floor);
    for creature in &area.creatures {
        assert!(targets.iter().any(|(_, key)| *key == creature));
    }
    for floor in area.additional_floors.iter().chain([&area.minimum.floor]) {
        assert!(targets.iter().any(|(p, _)| p.floor == *floor));
    }
    eprintln!("Realm guardian census: {}", targets.len());
    let mut runtime = o.runtime.lock().await;
    o.active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let mut actors = vec![];
    for (p, creature) in targets {
        let health = runtime
            .companion_policy(creature)
            .map_err(debug)?
            .maximum_health;
        let actor = runtime
            .admit_encounter_actor(creature, health, local(p))
            .map_err(debug)?;
        runtime
            .install_creature_policy(actor, creature)
            .map_err(debug)?;
        actors.push(actor);
    }
    drop(runtime);
    for (cmd, actor) in (1000..).zip(actors) {
        super::engworldchg_journals_fixtures::kill_actor(o, a, actor, cmd).await?;
    }
    Ok(())
}

async fn claim(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    reward: &Callback,
) -> TestResult {
    for expected in [Committed, Rejected] {
        let target = object_target(o, tile(at(reward)?), 2)?;
        assert_eq!(
            use_target(o, a, a.continuity.next_command_id, &target).await?,
            expected
        );
        let rows:Vec<(String,i64,String,i64)>=sqlx::query_as("SELECT bag.definition_production_key, bag.quantity::bigint, i.definition_production_key, i.quantity::bigint FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id) JOIN game_item_instances bag ON bag.item_instance_id=e.parent_item_instance_id JOIN game_item_container_entries c ON c.item_instance_id=bag.item_instance_id ORDER BY e.placement_ordinal").fetch_all(&h.pool).await?;
        assert_eq!(
            rows,
            [16244, 3659, 9034, 3027, 5882, 5791, 2995, 6570].map(|id| (
                "oteryn:item.tibia.i5949".to_owned(),
                1,
                format!("oteryn:item.tibia.i{id}"),
                1
            ))
        );
        let receipts: Vec<bool> = sqlx::query_scalar(
            "SELECT completes FROM game_character_quest_receipts WHERE transition_key=$1",
        )
        .bind(&reward.key)
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(receipts, [true]);
    }
    Ok(())
}
