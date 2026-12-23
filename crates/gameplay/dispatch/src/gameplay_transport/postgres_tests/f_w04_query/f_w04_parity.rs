use super::super::fixture::{Harness, debug, id};
use super::super::kill_reward_e2e_fixtures::scenario_thread;
use super::super::{Dependencies, TestResult, prepare_current_session};
use crate::content::ProductionKey;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::raid_live::RaidEffectProgress;
use oteryn_gameplay_encounter_rules::raid::{RaidCatalogue, RaidPosition, SelectedRaid};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use std::collections::{BTreeMap, BTreeSet};

struct Stage {
    at: i64,
    steps: u32,
    running: bool,
    alive: usize,
    notice: Option<&'static str>,
}

struct Trace {
    key: &'static str,
    stages: &'static [Stage],
    placements: &'static [usize],
    effects: &'static [i16],
    cleanup: bool,
}

#[test]
fn flower_firing_delivers_all_four_announcements_and_retains_one_hundred_dryads() -> TestResult {
    // Crystal 201189f8 data-global/scripts/raids/world_changes/flower_month.lua:7-22.
    // The calendar fires four announcement-and-spawn pairs, 15 minutes apart.
    run(
        "flower_firing_delivers_all_four_announcements_and_retains_one_hundred_dryads",
        "f_w04_flower",
        Trace {
            key: "oteryn:raid.raid.dryad_invasion",
            stages: &[
                Stage {
                    at: 0,
                    steps: 2,
                    running: true,
                    alive: 25,
                    notice: Some("Dryads have returned to protect the forest north of Edron."),
                },
                Stage {
                    at: 900_000,
                    steps: 4,
                    running: true,
                    alive: 50,
                    notice: Some(
                        "Dryads have returned to protect the northern forests near Ab'Dendriel.",
                    ),
                },
                Stage {
                    at: 1_800_000,
                    steps: 6,
                    running: true,
                    alive: 75,
                    notice: Some("Dryads have returned to protect the jungle of Tiquanda."),
                },
                Stage {
                    at: 2_700_000,
                    steps: 8,
                    running: true,
                    alive: 100,
                    notice: Some(
                        "Dryads have returned to protect their tree gardens underneath Cormaya.",
                    ),
                },
                // The next poll closes the run; the final wave stays queryable until then.
                Stage {
                    at: 2_700_000,
                    steps: 9,
                    running: false,
                    alive: 100,
                    notice: None,
                },
            ],
            placements: &[25, 25, 25, 25],
            effects: &[1, 2, 1, 2, 1, 2, 1, 2, 3],
            cleanup: false,
        },
    )
}

#[test]
fn persistent_badger_firing_closes_the_schedule_and_leaves_its_hundred_actors() -> TestResult {
    // Crystal 201189f8 data-global/raids/abdendriel/badgers.xml:3-5.
    run(
        "persistent_badger_firing_closes_the_schedule_and_leaves_its_hundred_actors",
        "f_w04_badger",
        Trace {
            key: "raid:badger",
            stages: &[
                Stage {
                    at: 0,
                    steps: 0,
                    running: true,
                    alive: 0,
                    notice: None,
                },
                Stage {
                    at: 1_000,
                    steps: 1,
                    running: true,
                    alive: 100,
                    notice: None,
                },
                // The next poll closes the run; the final wave stays queryable until then.
                Stage {
                    at: 1_000,
                    steps: 2,
                    running: false,
                    alive: 100,
                    notice: None,
                },
            ],
            placements: &[100],
            effects: &[2, 3],
            cleanup: false,
        },
    )
}

#[test]
fn sugar_mommy_firing_removes_the_unkilled_boss_at_the_source_timeout() -> TestResult {
    // Crystal 201189f8 data-global/scripts/raids/bosses/sugar_mommy.lua:14
    // and data/libs/systems/raids.lua:90 (raid boss timeout).
    run(
        "sugar_mommy_firing_removes_the_unkilled_boss_at_the_source_timeout",
        "f_w04_sugar_mommy",
        Trace {
            key: "raid:candia.sugarmommy",
            stages: &[
                Stage {
                    at: 0,
                    steps: 1,
                    running: true,
                    alive: 1,
                    notice: None,
                },
                Stage {
                    at: 86_399_999,
                    steps: 1,
                    running: true,
                    alive: 1,
                    notice: None,
                },
                Stage {
                    at: 86_400_000,
                    steps: 2,
                    running: false,
                    alive: 0,
                    notice: None,
                },
            ],
            placements: &[1],
            effects: &[2, 3],
            cleanup: true,
        },
    )
}

#[test]
fn dracola_precedes_the_eighteen_creature_wave_and_survives_schedule_completion() -> TestResult {
    // Crystal 201189f8 data-global/raids/venore/dracola.xml:4-6.
    run(
        "dracola_precedes_the_eighteen_creature_wave_and_survives_schedule_completion",
        "f_w04_dracola",
        Trace {
            key: "raid:venore.dracola",
            stages: &[
                Stage {
                    at: 0,
                    steps: 0,
                    running: true,
                    alive: 0,
                    notice: None,
                },
                Stage {
                    at: 1_000,
                    steps: 1,
                    running: true,
                    alive: 1,
                    notice: None,
                },
                Stage {
                    at: 2_000,
                    steps: 2,
                    running: true,
                    alive: 19,
                    notice: None,
                },
                // The next poll closes the run; the final wave stays queryable until then.
                Stage {
                    at: 2_000,
                    steps: 3,
                    running: false,
                    alive: 19,
                    notice: None,
                },
            ],
            placements: &[1, 18],
            effects: &[2, 2, 3],
            cleanup: false,
        },
    )
}

fn run(name: &'static str, tag: &'static str, trace: Trace) -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        eprintln!("POSTGRES_CASE_COMPLETED {name} route_less=true");
        return Ok(());
    };
    scenario_thread::run(name, move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async {
            let h = Harness::create_with_admission_seed(admin, tag, false, false).await?;
            let result = drive(&h, trace).await;
            let cleanup = h.cleanup().await;
            result?;
            cleanup
        })
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn drive(h: &Harness, trace: Trace) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let world_id = deps.admitted.world_id;
    let channel = deps.admitted.channel_id;
    let fired = id(91);
    let (controller, activated) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world_id, None);
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let catalogue = RaidCatalogue::embedded().map_err(debug)?;
    let key = ProductionKey::new(trace.key).map_err(debug)?;
    let source = catalogue.get(&key).ok_or("raid source")?;
    let selected = source.select([1; 32], fired).map_err(debug)?;
    let first = selected.areas.values().next().ok_or("raid area")?.from;
    let world = sparse_arena(&deps, active, &selected, first)?;
    let bundle = world.base().digest();
    deps.room = activated.qualified_room().clone();
    let cells = world
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let start = crate::content::NativeEntryStart {
        x: first.x,
        y: first.y,
        floor: first.floor,
    };
    let room = deps
        .room
        .bundle_view(
            cells.clone(),
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            start,
        )
        .ok_or("bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (first.x, first.y, first.floor),
    );
    seed(h, &deps, &pin, fired, bundle, &trace).await?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        channel,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        trace.placements.iter().sum::<usize>() + 1,
        pin,
    )
    .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.reset_epoch = 1;
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    let session = deps.admitted.game_session_id;
    let generation = deps.admitted.continuity.connection_generation;
    let hub = &owner.states.server_messages;
    assert!(hub.join(session, generation));
    let mut progress = RaidEffectProgress::default();
    for stage in trace.stages {
        owner
            .drive_raid_firing(fired, &key, &catalogue, bundle, stage.at, &mut progress)
            .await
            .map_err(|()| format!("raid {} at {} ms did not advance", key.as_str(), stage.at))?;
        let projected = h.root.query_raid_schedule(channel).await?;
        assert_eq!(projected.raid_key, trace.key);
        assert_eq!(projected.committed_steps, stage.steps, "time {}", stage.at);
        assert_eq!(projected.running, stage.running, "time {}", stage.at);
        assert_eq!(
            usize::try_from(projected.active_creatures)?,
            stage.alive,
            "time {}",
            stage.at
        );
        let actors = deps
            .runtime
            .lock()
            .await
            .raid_creatures(fired)
            .map_err(debug)?;
        assert_eq!(
            actors.iter().filter(|actor| actor.alive).count(),
            stage.alive
        );
        assert_eq!(
            hub.take(session, generation),
            stage
                .notice
                .map(|text| ServerMessage::Advance(text.to_owned()))
        );
        assert_eq!(hub.take(session, generation), None);
    }
    let placements: Vec<(i16, i64, bool)> = sqlx::query_as(
        "SELECT wave, count(*), bool_and(placed) FROM game_world_raid_creature_placements WHERE firing_id=encode($1,'hex')::uuid GROUP BY wave ORDER BY wave",
    ).bind(fired.as_slice()).fetch_all(&h.pool).await?;
    let expected = trace
        .placements
        .iter()
        .enumerate()
        .map(|(wave, &count)| {
            Ok::<_, std::num::TryFromIntError>((i16::try_from(wave)?, i64::try_from(count)?, true))
        })
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(placements, expected);
    let effects: Vec<(i16, i16)> = sqlx::query_as(
        "SELECT action_kind,state FROM game_world_raid_effects WHERE firing_id=encode($1,'hex')::uuid ORDER BY step_ordinal",
    ).bind(fired.as_slice()).fetch_all(&h.pool).await?;
    let expected: Vec<_> = trace.effects.iter().map(|&kind| (kind, 2)).collect();
    assert_eq!(effects, expected);
    let completion: Vec<(bool, i16)> = sqlx::query_as(
        "SELECT cleanup, state FROM game_world_raid_effects WHERE firing_id=encode($1,'hex')::uuid AND action_kind=3",
    ).bind(fired.as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(completion, [(trace.cleanup, 2)]);
    Ok(())
}

async fn seed(
    h: &Harness,
    deps: &Dependencies,
    pin: &ChannelContentPin,
    fired: [u8; 16],
    bundle: [u8; 32],
    trace: &Trace,
) -> TestResult {
    let world = deps.admitted.world_id;
    let channel = deps.admitted.channel_id;
    let deadline = trace.stages.last().ok_or("final trace stage")?.at;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'raid-test-map',$3,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
        .bind(world.as_bytes().as_slice()).bind(bundle.as_slice())
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice())
        .bind(pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query("INSERT INTO game_world_raid_schedules VALUES(encode($1,'hex')::uuid,$2,2,1,1,2,60000,0,NULL,false)")
        .bind(world.as_bytes().as_slice()).bind(trace.key).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_raid_firings VALUES(encode($1,'hex')::uuid,$2,1,encode($3,'hex')::uuid,1,0,$4,$5,1)")
        .bind(world.as_bytes().as_slice()).bind(trace.key).bind(fired.as_slice()).bind(deadline)
        .bind(bundle.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_raid_targets VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1)")
        .bind(fired.as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    Ok(())
}

// Use the existing boot fixture's terrain and create only tiles inside source
// rectangles. Flower's four areas span two floors and distant cities.
fn sparse_arena(
    deps: &Dependencies,
    active: &crate::content::ActiveGeneration,
    selected: &SelectedRaid,
    first: RaidPosition,
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::{bundle, sector::Tile, writer};
    let index = active
        .native_gameplay()
        .and_then(|native| native.item_index())
        .ok_or("Item index")?;
    let box_key = "oteryn:item.tibia.i2854";
    let coin_key = "oteryn:item.tibia.i3031";
    let backpack = index
        .definition_ref("Item", box_key, "definition-r1")
        .ok_or("container")?;
    let coin = index
        .definition_ref("Item", coin_key, "definition-r1")
        .ok_or("coin")?;
    let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
        (box_key, backpack.get() - 1),
        (coin_key, coin.get() - 1),
    );
    let mut parsed = bundle::read(&bytes)?;
    let grass = parsed
        .manifest
        .palette
        .first_mut()
        .ok_or("ground palette")?;
    grass.key = "oteryn:item.tibia.i100".into();
    grass.family = writer::Family::Item;
    grass.id = index
        .definition_ref("Item", &grass.key, "definition-r1")
        .ok_or("native ground definition")?
        .get()
        - 1;
    let template = parsed
        .sectors
        .first()
        .and_then(|sector| sector.tiles.first())
        .ok_or("ground tile")?
        .clone();
    let mut sectors = BTreeMap::new();
    let mut floors = BTreeSet::new();
    let extent = &mut parsed.manifest.world;
    extent.min_x = u16::MAX;
    extent.min_y = u16::MAX;
    extent.max_x = 0;
    extent.max_y = 0;
    for area in selected.areas.values() {
        assert_eq!(area.from.floor, area.to.floor);
        let floor = i8::try_from(-area.from.floor)?;
        floors.insert(floor);
        let left = u16::try_from(area.from.x)?;
        let right = u16::try_from(area.to.x)?;
        let top = u16::try_from(area.from.y)?;
        let bottom = u16::try_from(area.to.y)?;
        extent.min_x = extent.min_x.min(left);
        extent.min_y = extent.min_y.min(top);
        extent.max_x = extent.max_x.max(right + 1);
        extent.max_y = extent.max_y.max(bottom + 1);
        for y in top..=bottom {
            for x in left..=right {
                sectors
                    .entry((floor, y / 32, x / 32))
                    .or_insert_with(BTreeMap::new)
                    .insert(
                        (y, x),
                        Tile {
                            x,
                            y,
                            ..template.clone()
                        },
                    );
            }
        }
    }
    extent.floors = floors.into_iter().collect();
    let mut sectors: Vec<_> = sectors
        .into_iter()
        .map(|((floor, sy, sx), tiles)| writer::Sector {
            floor,
            sx,
            sy,
            tiles: tiles.into_values().collect(),
        })
        .collect();
    sectors.sort_by_key(bundle::order);
    let bytes = writer::write(&parsed.manifest, &sectors, &Default::default())?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: u16::try_from(first.x)?,
                y: u16::try_from(first.y)?,
                floor: i8::try_from(-first.floor)?,
            },
        },
        deps.admitted.world_id,
        deps.admitted.channel_id,
        |key| {
            Some(crate::map::facts::ItemDefinition {
                reference: index.definition_ref("Item", key, "definition-r1")?,
                solid: Some(false),
                blocks_projectile: false,
                pickupable: key != "oteryn:item.tibia.i100",
                door: false,
            })
        },
    )
    .map_err(debug)
}
