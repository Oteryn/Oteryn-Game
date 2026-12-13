//! The Channel respawn owner's Stag population against the installed bundle and creature policies.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, reset};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::world_respawns::night_cycle::NightCycle;
use crate::world_clock::{SUNRISE_START, SUNSET_START, TIBIAN_MINUTE_MS};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{Position, stag_surface as source};

#[test]
fn stag_surface_night_start_refill_and_dawn_cleanup_postgres() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("stag-surface", || {
        run(async |admin| {
            reset();
            let h =
                Harness::create_with_admission_seed(admin, "stag-surface", false, false).await?;
            let [exposed, covered, ..] = source::BLOCKS;
            let block_tiles = |origin: Position| {
                (0..8).flat_map(move |x| {
                    (0..8).map(move |y| Position {
                        x: origin.x + x,
                        y: origin.y + y,
                        ..origin
                    })
                })
            };
            let tiles: Vec<_> = block_tiles(exposed)
                .chain(block_tiles(covered))
                .chain(block_tiles(Position {
                    floor: covered.floor + 1,
                    ..covered
                }))
                .chain([source::BOSS_AT])
                .collect();
            let mut deps = Dependencies::new()?;
            let world_id = deps.admitted.world_id;
            let world = surface_map(&tiles, world_id, deps.admitted.channel_id)?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world_id,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("active generation")?;
            let cells = world
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?;
            let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
                world_id,
                1,
                generation.identity().server_artifact_digest(),
                generation.identity().client_artifact_digest(),
                world.frame_binding_digest(world_id),
                world.map_revision_digest(),
                (
                    i32::from(exposed.x),
                    i32::from(exposed.y),
                    -i16::from(exposed.floor),
                ),
            );
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                world_id,
                deps.admitted.channel_id,
                crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                256,
                pin,
            )
            .map_err(debug)?;
            generation
                .native_gameplay()
                .ok_or("native profiles")?
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
            deps.runtime = tokio::sync::Mutex::new(runtime);
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.movement_cells = (&cells).into();
            let mut runtime = owner.runtime.lock().await;
            let actors = |runtime: &ChannelRuntimeV1, key: &str| -> TestResult<Vec<_>> {
                Ok(runtime
                    .current_live_creature_census()
                    .map_err(debug)?
                    .into_iter()
                    .filter(|&actor| runtime.matches_live_creature_identity(actor, key.as_bytes()))
                    .collect())
            };
            let day = u64::from(oteryn_protocol_oteryn::world_clock::TIBIAN_MINUTES_PER_DAY)
                * TIBIAN_MINUTE_MS;
            let dusk = u64::from(SUNSET_START) * TIBIAN_MINUTE_MS;
            let dawn = u64::from(SUNRISE_START) * TIBIAN_MINUTE_MS;
            let mut cycle = NightCycle::default();
            cycle
                .tick_stag(&owner, &mut runtime, Some(dusk))
                .map_err(debug)?;
            assert!(actors(&runtime, source::BOSS)?.is_empty());
            cycle
                .tick_stag(&owner, &mut runtime, Some(dusk + 5_000))
                .map_err(debug)?;
            assert_eq!(actors(&runtime, source::BOSS)?.len(), 1);
            let mut at = dusk + 5_000;
            for hour in 1..=32 {
                if !actors(&runtime, source::HARPY)?.is_empty() {
                    break;
                }
                cycle
                    .tick_stag(&owner, &mut runtime, Some(hour * day + dawn))
                    .map_err(debug)?;
                assert!(actors(&runtime, source::BOSS)?.is_empty());
                at = hour * day + dusk;
                cycle
                    .tick_stag(&owner, &mut runtime, Some(at))
                    .map_err(debug)?;
            }
            let harpies = actors(&runtime, source::HARPY)?;
            assert_eq!(
                harpies.len(),
                source::HARPIES_PER_BLOCK,
                "only the exposed block fills"
            );
            let killed = harpies[0];
            assert!(runtime.kill_creature_for_test(killed));
            let boss = actors(&runtime, source::BOSS)?[0];
            assert!(runtime.kill_creature_for_test(boss));
            cycle
                .tick_stag(&owner, &mut runtime, Some(at + source::REFILL_MS - 1))
                .map_err(debug)?;
            assert_eq!(actors(&runtime, source::HARPY)?.len(), harpies.len() - 1);
            cycle
                .tick_stag(&owner, &mut runtime, Some(at + source::REFILL_MS))
                .map_err(debug)?;
            assert_eq!(actors(&runtime, source::HARPY)?.len(), harpies.len());
            assert!(
                actors(&runtime, source::BOSS)?.is_empty(),
                "Osverger gets a single attempt"
            );
            let other = runtime
                .admit_current_native_world_creature(
                    source::HARPY,
                    crate::foundation::MovementLocalPosition {
                        x: i32::from(covered.x),
                        y: i32::from(covered.y),
                        floor: -i16::from(covered.floor),
                    },
                    |_, _| Some(true),
                )
                .map_err(debug)?;
            cycle
                .tick_stag(&owner, &mut runtime, Some((at / day + 1) * day + dawn))
                .map_err(debug)?;
            assert_eq!(actors(&runtime, source::HARPY)?, vec![other]);

            let next_hour = at / day + 1;
            cycle
                .tick_stag(&owner, &mut runtime, Some(next_hour * day + dusk))
                .map_err(debug)?;
            assert_eq!(actors(&runtime, source::BOSS)?.len(), 1);
            cycle
                .tick_stag(&owner, &mut runtime, Some((next_hour + 1) * day + dawn))
                .map_err(debug)?;
            assert!(actors(&runtime, source::BOSS)?.is_empty());
            assert_eq!(actors(&runtime, source::HARPY)?, vec![other]);
            Ok(())
        })
    })
}

fn surface_map(
    positions: &[Position],
    world: crate::foundation::WorldId,
    channel: crate::foundation::ChannelId,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::{boot, overlay};
    use oteryn_world_bundle::{bundle, sector, writer};
    let (seed, mut pins) = boot::tests::floor_bundle();
    let mut manifest = bundle::read(&seed)?.manifest;
    manifest.palette.truncate(1); // Real source grass from the floor fixture.
    manifest.world = writer::Extent {
        min_x: positions.iter().map(|pos| pos.x).min().ok_or("surface x")?,
        min_y: positions.iter().map(|pos| pos.y).min().ok_or("surface y")?,
        max_x: positions.iter().map(|pos| pos.x).max().ok_or("surface x")? + 1,
        max_y: positions.iter().map(|pos| pos.y).max().ok_or("surface y")? + 1,
        floors: positions
            .iter()
            .map(|pos| pos.floor)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect(),
    };
    let mut grouped = std::collections::BTreeMap::<_, Vec<_>>::new();
    for &Position { x, y, floor } in positions {
        grouped
            .entry((floor, x / 32, y / 32))
            .or_default()
            .push(sector::Tile {
                x,
                y,
                flags: 0,
                house: 0,
                zones: Vec::new(),
                items: vec![sector::Item {
                    palette: 0,
                    depth: 0,
                    attrs: Default::default(),
                }],
            });
    }
    let mut sectors: Vec<_> = grouped
        .into_iter()
        .map(|((floor, sx, sy), mut tiles)| {
            tiles.sort_by_key(|tile| (tile.y, tile.x));
            writer::Sector {
                floor,
                sx,
                sy,
                tiles,
            }
        })
        .collect();
    sectors.sort_by_key(writer::order);
    let bytes = writer::write(&manifest, &sectors, &Default::default())?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let [start, ..] = source::BLOCKS;
    boot::boot(
        &bytes,
        &boot::BootPins {
            map_revision: overlay::map_revision(&base),
            bundle: pins,
            start: overlay::TilePos {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        },
        world,
        channel,
        |_| None,
    )
    .map_err(debug)
}
