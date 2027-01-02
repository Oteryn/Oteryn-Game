//! Prepare a free character beside the nest, an open reset and an occupied landing.
//! Only step intents move the player. Native damage and the death drain own credit.
use super::engworldchg_journals_fixtures::{kill_actor, step};
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::spider_nest_fixtures::recipe;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1, GameSessionId, MovementLocalPosition, NodeId};
use crate::gameplay_transport::drive_owner_spawns;
use crate::map::{boot, overlay::TilePos};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_world_change::owner::encounters::{Cell, Encounter};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, West};
use oteryn_world_bundle::{bundle, layers::Layer, sector};
use std::{collections::BTreeMap, time::Instant};

#[test]
fn spider_nest_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "spider_nest_journey", true, false).await?;
        scenario_thread::with_fixture(h, play).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED spider_nest_full_journey duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let nest = recipe()?;
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let world = deps.admitted.world_id;
    let session = deps.admitted.game_session_id;
    let epoch = (1..=1000)
        .find(|epoch| {
            let day =
                oteryn_gameplay_world_change::daily::roll_calendar(world.as_bytes(), *epoch, 1, 1);
            nest.is_open(day.encounters)
                && oteryn_gameplay_world_change::recipes::Selected::roll(world.as_bytes(), *epoch)
                    .is_ok_and(|choices| choices.passage(nest.entry.0).is_some())
        })
        .ok_or("open reset")?;
    super::world_journey_day::publish(h, world, epoch).await?;
    let day = h
        .root
        .world_changes(world, epoch)
        .await?
        .ok_or("published day")?;
    assert!(day.layers().contains(&nest.open_layer.as_str()));
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("generation")?;
    let native = active.native_gameplay().ok_or("native content")?;
    let index = native.item_index().ok_or("item index")?;
    let map = nest_map(nest)?
        .compose_epoch_admitted_layers(epoch, &day.layers(), &day.exit_layers())
        .map_err(debug)?
        .with_daily_map(crate::map::daily::DailyMap {
            seed: [7; 32],
            fungus: false,
            grimvale_full_moon: false,
            items: Vec::new(),
            trader: None,
            variants: None,
            recipes: day.recipes,
            lumberjack: false,
            thornfire_stage: 0,
            seasonal_items: Vec::new(),
            lake_state: None,
            rotating_spawns: None,
            unavailable_variants: oteryn_gameplay_world_change::recipes::definitions()?
                .iter()
                .filter(|d| d.key != nest.key)
                .map(|d| d.key.as_str())
                .collect(),
        })
        .boot(world, deps.admitted.channel_id, |key| {
            Some(crate::map::facts::ItemDefinition {
                reference: index.definition_ref("Item", key, "definition-r1")?,
                solid: Some(false),
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        })
        .map_err(debug)?;
    assert!(map.base().active_layers().contains(&nest.open_layer));
    assert!(map.facts().daily_variant_passage(nest.entry.0));
    let cells = map
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let start = local(nest.exit.1);
    let pin = ChannelContentPin::from_activation(
        world,
        1,
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        map.frame_binding_digest(world),
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    runtime
        .install_world_change_cycles(
            epoch,
            day.counter_cycles()
                .map(|(key, generation)| (key.to_owned(), generation))
                .collect(),
        )
        .map_err(debug)?;
    let player = runtime.reserve_fresh_session(session).map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(player).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    let blocker = runtime
        .reserve_fresh_session(GameSessionId::decode(&id(87)).map_err(debug)?)
        .map_err(debug)?;
    let blocker = runtime.commit_fresh_session(blocker).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(blocker, local(nest.entry.1))
        .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let policy = runtime.companion_policy(&nest.creature).map_err(debug)?;
    let home = local(nest.home);
    let spawn = oteryn_gameplay_entities::carrier::ActivationSpawnPoint::from((
        (home.x, home.y, home.floor),
        nest.respawn_ms,
        nest.creature.clone(),
        u64::try_from(policy.maximum_health)?,
        policy.blocked_by_nearby_players,
    ));
    runtime
        .begin_activation_spawn_sources(vec![(vec![spawn], 5000)])
        .map_err(debug)?;
    runtime.realize_activation_spawn_window(0).map_err(debug)?;
    let (point, _, boss) = runtime.spawn_point_creatures()[0];
    assert!(boss.is_some());
    runtime
        .bind_world_spawn_source(point.source, &nest.key, epoch)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.reset_epoch = epoch;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "fence")?
        .ok_or("session fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    let mut player = deps.admitted;
    player.runtime_actor = Some(deps.actor);
    player.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
    player.item_fence = Some(fence.item_fence());
    owner.admit_progression_session(&mut player).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&player).await;

    let walk =
        async |player: &mut super::AdmittedSession, command, direction, expected| -> TestResult {
            step(&owner, player, command, direction).await?;
            let at = owner
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?;
            assert_eq!(at.position(), local(expected), "step {command}");
            Ok(())
        };
    // A second player occupies the arrival pad. No transfer or progress is possible.
    walk(&mut player, 1, West, nest.exit.1).await?;
    progress(h, nest, 0).await?;
    owner
        .runtime
        .lock()
        .await
        .remove_test_actor(blocker)
        .map_err(debug)?;

    for visit in 1..=nest.kill_goal {
        let command = 10 * u64::from(visit);
        walk(&mut player, command, West, nest.entry.1).await?;
        progress(h, nest, visit - 1).await?;
        let target = owner.runtime.lock().await.spawn_point_creatures()[0]
            .2
            .ok_or("live Mamma Longlegs")?;
        // kill_actor replays the lethal observation and drains twice.
        kill_actor(&owner, &player, target, command + 1).await?;
        progress(h, nest, visit).await?;
        walk(&mut player, command + 2, East, nest.home).await?;
        walk(&mut player, command + 3, East, nest.exit.1).await?;
        if visit < nest.kill_goal {
            let mut rt = owner.runtime.lock().await;
            let clock =
                owner.owner_now().get() + u64::from(visit) * (nest.respawn_ms * 1000 + 5_000_000);
            drive_owner_spawns(&mut rt, clock);
            let due = rt
                .pending_respawn(point)
                .ok_or("scheduled respawn")?
                .due_micros;
            drive_owner_spawns(&mut rt, due);
            drive_owner_spawns(&mut rt, due + 4_200_000);
        }
    }
    walk(
        &mut player,
        10 * u64::from(nest.kill_goal) + 4,
        West,
        nest.exit.1,
    )
    .await?;
    let attempts: (i64,i64) = sqlx::query_as("SELECT count(*) FILTER (WHERE admitted), count(*) FILTER (WHERE NOT admitted) FROM game_daily_variant_entries").fetch_one(&h.pool).await?;
    assert_eq!(attempts, (i64::from(nest.kill_goal), 1));
    progress(h, nest, nest.kill_goal).await
}

async fn progress(h: &Harness, nest: &Encounter, kills: u32) -> TestResult {
    let actual:(i64,i64,i64)=sqlx::query_as(
        "SELECT (SELECT coalesce(sum(progress),0)::bigint FROM game_character_achievement_progress WHERE achievement_key=$1),
        (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1),
        (SELECT count(*) FROM game_world_change_credit_receipts WHERE source_kind=5)"
    ).bind(&nest.achievement).fetch_one(&h.pool).await?;
    assert_eq!(
        actual,
        (
            i64::from(kills),
            i64::from(kills == nest.kill_goal),
            i64::from(kills)
        )
    );
    Ok(())
}

fn local((x, y, z): Cell) -> MovementLocalPosition {
    MovementLocalPosition {
        x: x.into(),
        y: y.into(),
        floor: z.into(),
    }
}

// Compile just the nest's open layer on the same small bundle as daily_variant_passage.
fn nest_map(nest: &Encounter) -> TestResult<boot::CheckedBundle> {
    let (bytes, mut pins) = boot::tests::bundle();
    let mut data = bundle::read(&bytes)?;
    let mut ground = data
        .manifest
        .palette
        .iter()
        .find(|e| e.key == "terrain:grass")
        .ok_or("ground")?
        .clone();
    ground.id = 0;
    data.manifest.palette = vec![ground.clone()];
    let source: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/encounters/world-changes/layers.json"
    )))?;
    let layer = source["layers"]
        .as_array()
        .ok_or("layers")?
        .iter()
        .find(|l| l["key"] == nest.open_layer)
        .ok_or("open layer")?;
    let tiles: Vec<oteryn_gameplay_world_change::recipes::Tile> =
        serde_json::from_value(layer["tiles"].clone())?;
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    let mut palette = Vec::<bundle::PaletteEntry>::new();
    for tile in tiles {
        let (x, y, z) = tile.position;
        let [(appearance, None, None)] = tile.entries.as_slice() else {
            return Err("expected bare terrain".into());
        };
        ground.key = format!("oteryn:terrain.tibia.i{appearance}");
        let index = palette
            .iter()
            .position(|entry| entry.key == ground.key)
            .unwrap_or(palette.len());
        if index == palette.len() {
            ground.id = index.try_into()?;
            palette.push(ground.clone());
        }
        groups
            .entry((-z, y / 32, x / 32))
            .or_default()
            .push(sector::Tile {
                x,
                y,
                flags: tile.flags.unwrap_or_default(),
                house: 0,
                zones: vec![],
                items: vec![sector::Item {
                    palette: index.try_into()?,
                    depth: 0,
                    attrs: Default::default(),
                }],
            });
    }
    let mut sectors: Vec<_> = groups
        .into_iter()
        .map(|((floor, sy, sx), mut tiles)| {
            tiles.sort_by_key(|t| (t.y, t.x));
            bundle::Sector {
                floor,
                sy,
                sx,
                tiles,
            }
        })
        .collect();
    sectors.sort_by_key(bundle::order);
    let (x, y, z) = nest.exit.1;
    data.manifest.world = bundle::Extent {
        min_x: nest.entry.1.0,
        min_y: y,
        max_x: x + 1,
        max_y: y + 1,
        floors: vec![-nest.home.2, -z],
    };
    data.manifest.palette = palette.clone();
    let layer = Layer {
        key: nest.open_layer.clone(),
        palette,
        sectors: sectors.clone(),
    };
    for sector in &mut sectors {
        for tile in &mut sector.tiles {
            tile.items[0].palette = 0;
        }
    }
    let bytes = oteryn_world_bundle::writer::write_with_layers(
        &data.manifest,
        &sectors,
        &Default::default(),
        &Default::default(),
        &[layer],
    )?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    boot::check(
        bytes,
        boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: TilePos { x, y, floor: -z },
        },
    )
    .map_err(debug)
}
