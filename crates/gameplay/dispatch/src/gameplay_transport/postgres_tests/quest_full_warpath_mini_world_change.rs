use std::collections::{BTreeMap, BTreeSet};

use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1, GameSessionId, MovementLocalPosition, NodeId};
use crate::map::{boot, overlay::TilePos};
use oteryn_gameplay_world_change::recipes::{self as variants, Position, Selected};
use oteryn_world_bundle::{bundle, sector};

use super::engworldchg_journals_fixtures::{kill_actor, step};
use oteryn_gameplay_entities::{
    carrier::{ActivationSpawnPoint, SpawnDefinition},
    content_adapters::NativeGameplayRuntimeExt,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, North, South};

#[test]
fn warpath_guards_bibby_and_reentry() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async move |admin| {
            let catalogue: serde_json::Value =
                serde_json::from_str(oteryn_gameplay_world_change::owner::CATALOGUE_JSON)?;
            let row = catalogue["entries"]
                .as_array()
                .ok_or("world changes")?
                .iter()
                .find(|r| r["quest"] == "oteryn:quest.authored.warpath_mini_world_change")
                .ok_or("Warpath")?;
            assert_eq!(row["status"], "QUALIFIED");
            let key = row["key"].as_str().ok_or("world change key")?;
            let h =
                Harness::create_with_admission_seed(admin, "warpath_journey", true, false).await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut deps = Dependencies::new()?;
            let selection = (1..1_000)
                .find_map(|epoch| {
                    let selected = Selected::roll(deps.admitted.world_id.as_bytes(), epoch).ok()?;
                    let (definition, portal) = selected
                        .active()
                        .filter(|(d, _)| d.key == key)
                        .find_map(|(d, v)| {
                            v.portals.iter().find(|portal| !portal.exit).map(|p| (d, p))
                        })?;
                    Some((epoch, selected, definition, portal))
                })
                .ok_or("active entrance")?;
            let (epoch, selected, definition, portal) = selection;
            let metadata = [7_u8; 32];
            super::world_journey_day::publish(&h, deps.admitted.world_id, epoch).await?;

            let (controller, activation) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            let active = controller.active().ok_or("active content")?;
            let native = active.native_gameplay().ok_or("native content")?;
            let index = native.item_index().ok_or("item index")?;
            let origin = (portal.position.0 - 1, portal.position.1, portal.position.2);
            let (bytes, mut pins) = passage_bundle(definition, origin)?;
            pins.digest = bundle::read(&bytes)?.digest;
            let base = crate::map::load(&bytes, &pins).map_err(debug)?;
            let checked = boot::check(
                bytes,
                boot::BootPins {
                    start: TilePos {
                        x: origin.0,
                        y: origin.1,
                        floor: -origin.2,
                    },
                    map_revision: crate::map::overlay::map_revision(&base),
                    bundle: pins,
                },
            )
            .map_err(debug)?
            .compose_epoch_admitted_layers(epoch, &[], &[])
            .map_err(debug)?;
            let map = checked
                .with_daily_map(crate::map::daily::DailyMap {
                    seed: metadata,
                    fungus: false,
                    grimvale_full_moon: false,
                    items: Vec::new(),
                    trader: None,
                    variants: None,
                    recipes: selected,
                    lumberjack: false,
                    thornfire_stage: 0,
                    seasonal_items: Vec::new(),
                    lake_state: None,
                    rotating_spawns: None,
                    unavailable_variants: variants::definitions()?
                        .iter()
                        .filter(|d| d.key != key)
                        .map(|d| d.key.as_str())
                        .collect(),
                })
                .boot(deps.admitted.world_id, deps.admitted.channel_id, |key| {
                    Some(crate::map::facts::ItemDefinition {
                        reference: index.definition_ref("Item", key, "definition-r1")?,
                        solid: Some(false),
                        blocks_projectile: false,
                        pickupable: false,
                        door: false,
                    })
                })
                .map_err(debug)?;
            assert!(map.facts().daily_variant_passage(portal.position));
            for (x, y, floor) in [origin, portal.position, portal.destination] {
                assert!(
                    map.enterable(TilePos {
                        x,
                        y,
                        floor: -floor
                    }),
                    "fixture cell {x},{y},{floor} must be walkable"
                );
            }
            let cells = map
                .movement_cells(activation.qualified_room().movement_cells())
                .map_err(debug)?;
            let pin = ChannelContentPin::from_activation(
                deps.admitted.world_id,
                1,
                active.identity().server_artifact_digest(),
                active.identity().client_artifact_digest(),
                map.frame_binding_digest(deps.admitted.world_id),
                map.map_revision_digest(),
                (
                    i32::from(origin.0),
                    i32::from(origin.1),
                    i16::from(origin.2),
                ),
            );

            assert!(!portal.premium && !portal.promoted && portal.min_level == 0);
            let exit = selected
                .variant(definition)
                .ok_or("camp")?
                .portals
                .iter()
                .find(|p| p.exit)
                .ok_or("exit")?;
            let (_, roster) = map
                .daily_variant_spawns()
                .find(|(name, _)| *name == key)
                .ok_or("camp roster")?;
            let (boss, guards) = roster.split_last().ok_or("boss")?;
            assert_eq!(boss.after_kills, Some(guards.len()));
            assert_eq!(boss.creature, "oteryn:creature.bibby_bloodbath");
            let mut counts = BTreeMap::new();
            for guard in guards {
                *counts.entry(guard.creature.as_str()).or_insert(0) += 1;
            }
            // Warpath Mini World Change/Spoiler, revision 944151.
            assert_eq!(
                counts,
                BTreeMap::from([
                    ("oteryn:creature.orc_berserker", 2),
                    ("oteryn:creature.orc_leader", 1),
                    ("oteryn:creature.orc_warlord", 3)
                ])
            );
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                deps.admitted.world_id,
                deps.admitted.channel_id,
                NodeId::decode(&id(1)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                // Activation reserves half the slots in a small channel for player admission.
                (roster.len() + 1) * 2,
                pin,
            )
            .map_err(debug)?;
            let session = deps.admitted.game_session_id;
            let player = runtime.reserve_fresh_session(session).map_err(debug)?;
            deps.actor = runtime.commit_fresh_session(player).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(deps.actor, local(origin))
                .map_err(debug)?;

            native
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
            activate(&mut runtime, roster, key, epoch)?;
            let blocker = runtime
                .reserve_fresh_session(GameSessionId::decode(&id(87)).map_err(debug)?)
                .map_err(debug)?;
            let blocker = runtime.commit_fresh_session(blocker).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(blocker, local(portal.destination))
                .map_err(debug)?;
            deps.runtime = tokio::sync::Mutex::new(runtime);
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            owner.movement_cells = (&cells).into();
            owner.reset_epoch = epoch;
            let quests =
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?;
            owner.quest_catalogue = Some(std::sync::Arc::new(quests.catalogue().clone()));
            deps.initialize(&owner).await;
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(|()| "session fence")?
                .ok_or("session fence")?;

            deps.bind_lease(fence.item_fence()).await?;
            let mut player = deps.admitted;
            player.first_entry =
                crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
            player.item_fence = Some(fence.item_fence());
            player.runtime_actor = Some(deps.actor);
            owner.admit_progression_session(&mut player).await;
            owner.admit_quest_session(&player).await;
            let attempts = || {
                sqlx::query_as::<_, (i64, i64)>(
                    "SELECT count(*) FILTER (WHERE admitted), count(*) FILTER (WHERE NOT admitted)
                     FROM game_daily_variant_entries",
                )
                .fetch_one(&h.pool)
            };
            let clock = || {
                sqlx::query_scalar::<_, i64>(
                    "SELECT last_entry_attempt_ms FROM game_daily_variant_warpath",
                )
                .fetch_one(&h.pool)
            };
            let awards = || {
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM game_account_achievements
                     WHERE achievement_key='oteryn:achievement/bibby_s_bloodbath'",
                )
                .fetch_one(&h.pool)
            };
            // The landing must be free. A refused step cannot start the personal clock.
            step(&owner, &mut player, 1, East).await?;
            assert_eq!(attempts().await?, (0, 0));
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_daily_variant_warpath")
                    .fetch_one(&h.pool)
                    .await?,
                0
            );
            {
                let mut rt = owner.runtime.lock().await;
                assert_eq!(
                    rt.read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position(),
                    local(origin)
                );
                rt.remove_test_actor(blocker).map_err(debug)?;
            }
            step(&owner, &mut player, 2, East).await?;
            assert_eq!(attempts().await?, (1, 0));
            let entered = clock().await?;
            assert!(entered > 0);
            let points = {
                let rt = owner.runtime.lock().await;
                assert_eq!(
                    rt.read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position(),
                    local(portal.destination)
                );
                rt.spawn_point_creatures()
            };
            let (dormant, live) = points.split_last().ok_or("camp sources")?;
            assert_eq!(dormant.1, local(boss.position));
            assert!(dormant.2.is_none());
            assert_eq!(live.len(), guards.len());
            for ((command, (_, home, actor)), guard) in (100..).zip(live).zip(guards) {
                let actor = actor.ok_or("live guard")?;
                {
                    let rt = owner.runtime.lock().await;
                    assert_eq!(*home, local(guard.position));
                    assert_eq!(
                        rt.companion_snapshot(actor)
                            .map_err(debug)?
                            .state
                            .policy
                            .definition_key,
                        guard.creature
                    );
                    assert!(rt.pending_respawn(dormant.0).is_none());
                    assert!(
                        rt.spawn_point_creatures()
                            .last()
                            .is_some_and(|p| p.2.is_none()),
                        "Bibby before final guard"
                    );
                }
                kill_actor(&owner, &player, actor, command).await?;
                let mut rt = owner.runtime.lock().await;
                crate::gameplay_transport::drive_owner_spawns(&mut rt, owner.owner_now().get());
            }
            assert_eq!(awards().await?, 0);
            let bibby = {
                let mut rt = owner.runtime.lock().await;
                crate::gameplay_transport::drive_owner_spawns(
                    &mut rt,
                    owner.owner_now().get() + boot::BUNDLE_OCCUPANCY_RETRY_MS * 1000,
                );
                let actor = rt
                    .spawn_point_creatures()
                    .last()
                    .and_then(|p| p.2)
                    .ok_or("Bibby after last guard")?;
                assert_eq!(
                    rt.companion_snapshot(actor)
                        .map_err(debug)?
                        .state
                        .policy
                        .definition_key,
                    boss.creature
                );
                actor
            };
            let command = u64::try_from(guards.len())? + 100;
            kill_actor(&owner, &player, bibby, command).await?;
            assert!(
                owner
                    .runtime
                    .lock()
                    .await
                    .spawn_point_creatures()
                    .last()
                    .is_some_and(|p| p.2.is_none())
            );
            let granted = awards().await?;
            assert_eq!(granted, 1, "Bibby's Bloodbath after the credited kill");
            let completion = super::engworldchg_journals_fixtures::value(
                &h,
                "oteryn:quest-progress/authored/warpath_mini_world_change/s4",
            )
            .await?;
            // Only wire steps consume the transport sequence. Kill commands use the combat owner.
            for (id, direction, refused) in [(3, North, 0), (4, South, 1)] {
                step(&owner, &mut player, id, direction).await?;
                let at = owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?;
                assert_eq!(at.position(), local(exit.destination));
                assert_eq!(attempts().await?, (1, refused));
            }
            assert!(clock().await? > entered);
            assert_eq!(awards().await?, granted);
            eprintln!(
                "POSTGRES_CASE_COMPLETED {} guards={} Bibby killed awards={granted} s4={completion} duration={:?}",
                row["title"],
                guards.len(),
                start.elapsed()
            );
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        },
    )
}

// Same source bindings as game-server daily_world_changes::append_variant_spawns
// and serve::realize_activation_paced_with_guards, using the projected cohort.
fn activate(
    rt: &mut ChannelRuntimeV1,
    roster: &[variants::Spawn],
    key: &str,
    epoch: u64,
) -> TestResult {
    let mut definitions = Vec::new();
    for spawn in roster {
        let policy = rt.companion_policy(&spawn.creature).map_err(debug)?;
        let cell = local(spawn.position);
        let point = ActivationSpawnPoint::from((
            (cell.x, cell.y, cell.floor),
            u64::from(spawn.respawn_ms),
            spawn.creature.clone(),
            u64::try_from(policy.maximum_health)?,
            policy.blocked_by_nearby_players,
        ));
        let mut definition =
            SpawnDefinition::from_activation_source((vec![point], boot::BUNDLE_OCCUPANCY_RETRY_MS))
                .map_err(debug)?;
        if let Some(count) = spawn.after_kills {
            let homes = roster[..count]
                .iter()
                .map(|guard| {
                    let p = local(guard.position);
                    ((p.x, p.y, p.floor), guard.creature.clone())
                })
                .collect();
            definition = definition.with_kill_prerequisites(homes).map_err(debug)?;
        }
        definitions.push(definition);
    }
    rt.begin_spawn_definitions(definitions).map_err(debug)?;
    assert_eq!(
        rt.realize_activation_spawn_window(0)
            .map_err(debug)?
            .remaining,
        0
    );
    for (point, _, _) in rt.spawn_point_creatures() {
        rt.bind_world_spawn_source(point.source, key, epoch)
            .map_err(debug)?;
    }
    Ok(())
}

fn local((x, y, z): Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(x),
        y: i32::from(y),
        floor: i16::from(z),
    }
}

fn passage_bundle(
    definition: &variants::Definition,
    origin: Position,
) -> TestResult<(Vec<u8>, crate::map::BundlePins)> {
    let (bytes, pins) = boot::tests::bundle();
    let mut data = bundle::read(&bytes)?;
    let mut ground = data
        .manifest
        .palette
        .iter()
        .find(|entry| entry.key == "terrain:grass")
        .ok_or("test ground")?
        .clone();
    data.manifest.palette = vec![ground.clone()];
    // Daily layers replace the whole tile. Keep each recipe's bottom entry as ground.
    let grounds: BTreeSet<_> = definition
        .inactive_tiles
        .iter()
        .chain(
            definition
                .variants
                .iter()
                .flat_map(|variant| &variant.tiles),
        )
        .filter_map(|tile| tile.entries.first().map(|entry| entry.0))
        .collect();
    for appearance in grounds {
        ground.key = format!("oteryn:terrain.tibia.i{appearance}");
        ground.id = u32::try_from(data.manifest.palette.len())?;
        data.manifest.palette.push(ground.clone());
    }
    let positions: BTreeSet<_> = definition
        .inactive_tiles
        .iter()
        .map(|t| t.position)
        .chain(definition.variants.iter().flat_map(|v| {
            v.tiles
                .iter()
                .map(|t| t.position)
                .chain(v.spawns.iter().map(|s| s.position))
                .chain(v.npcs.iter().map(|n| n.position))
                .chain(v.barriers.iter().copied())
                .chain(v.portals.iter().flat_map(|p| [p.position, p.destination]))
        }))
        .chain([origin])
        .collect();
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for &(x, y, z) in &positions {
        groups
            .entry((-z, y / 32, x / 32))
            .or_default()
            .push(sector::Tile {
                x,
                y,
                flags: 0,
                house: 0,
                zones: vec![],
                items: vec![sector::Item {
                    palette: 0,
                    depth: 0,
                    attrs: Default::default(),
                }],
            });
    }
    data.manifest.world = bundle::Extent {
        min_x: positions.iter().map(|p| p.0).min().ok_or("x minimum")?,
        min_y: positions.iter().map(|p| p.1).min().ok_or("y minimum")?,
        max_x: positions.iter().map(|p| p.0).max().ok_or("x maximum")? + 1,
        max_y: positions.iter().map(|p| p.1).max().ok_or("y maximum")? + 1,
        floors: positions
            .iter()
            .map(|p| -p.2)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
    };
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
    Ok((
        oteryn_world_bundle_compiler::bundle::write_with_npcs(
            &data.manifest,
            &sectors,
            &Default::default(),
            &Default::default(),
        )?,
        pins,
    ))
}
