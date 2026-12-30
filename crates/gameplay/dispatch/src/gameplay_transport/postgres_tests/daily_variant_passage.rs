use std::collections::{BTreeMap, BTreeSet};

use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1, GameSessionId, MovementLocalPosition, NodeId};
use crate::map::{boot, overlay::TilePos};
use oteryn_gameplay_world_change::recipes::{self as variants, Position, Selected};
use oteryn_world_bundle::{bundle, sector};

#[test]
fn warpath_occupied_landing_leaves_no_admission_or_cooldown() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    run("warpath", false)
}

#[test]
fn spider_nest_occupied_landing_leaves_no_admission_or_visit() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    run("spider_nest", false)
}

#[test]
fn warpath_portal_exit_and_cooldown() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run("warpath", true)
}

fn run(key: &'static str, revisit: bool) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "blocked_daily_passage", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let selection = (1..1_000).find_map(|epoch| {
            let selected = Selected::roll(deps.admitted.world_id.as_bytes(), epoch).ok()?;
            let (definition, portal) = selected.active().filter(|(d, _)| d.key == key)
                .find_map(|(d, v)| v.portals.iter().find(|portal| !portal.exit).map(|p| (d, p)))?;
            Some((epoch, selected, definition, portal))
        }).ok_or("active entrance")?;
        let (epoch, selected, definition, portal) = selection;
        let metadata = [7_u8; 32];
        super::world_journey_day::publish(&h, deps.admitted.world_id, epoch).await?;

        let (controller, activation) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id, "content-1",
        )?;
        let active = controller.active().ok_or("active content")?;
        let native = active.native_gameplay().ok_or("native content")?;
        let index = native.item_index().ok_or("item index")?;
        let origin = (portal.position.0 - 1, portal.position.1, portal.position.2);
        let (bytes, mut pins) = passage_bundle(definition, origin)?;
        pins.digest = bundle::read(&bytes)?.digest;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let checked = boot::check(bytes, boot::BootPins {
            start: TilePos { x: origin.0, y: origin.1, floor: -origin.2 },
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
        }).map_err(debug)?.compose_epoch_admitted_layers(epoch, &[], &[]).map_err(debug)?;
        let map = checked.with_daily_map(crate::map::daily::DailyMap {
            seed: metadata, fungus: false, grimvale_full_moon: false, items: Vec::new(),
            trader: None, variants:None,recipes:selected,lumberjack:false,thornfire_stage:0,seasonal_items:Vec::new(),lake_state:None,rotating_spawns:None,
            unavailable_variants: variants::definitions()?.iter()
                .filter(|d| d.key != key).map(|d| d.key.as_str()).collect(),
        }).boot(deps.admitted.world_id, deps.admitted.channel_id, |key| {
            Some(crate::map::facts::ItemDefinition {
                reference: index.definition_ref("Item", key, "definition-r1")?,
                solid: Some(false), blocks_projectile: false, pickupable: false, door: false,
            })
        }).map_err(debug)?;
        assert!(map.facts().daily_variant_passage(portal.position));
        for (x, y, floor) in [origin, portal.position, portal.destination] {
            assert!(map.enterable(TilePos { x, y, floor: -floor }), "fixture cell {x},{y},{floor} must be walkable");
        }
        let cells = map.movement_cells(activation.qualified_room().movement_cells()).map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id, 1, active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(), map.frame_binding_digest(deps.admitted.world_id),
            map.map_revision_digest(), (i32::from(origin.0), i32::from(origin.1), i16::from(origin.2)),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id, deps.admitted.channel_id, NodeId::decode(&id(1)).map_err(debug)?,
            1, 1, 1, "runtime-scope-assignment:1", 2, pin,
        ).map_err(debug)?;
        let session = deps.admitted.game_session_id;
        let player = runtime.reserve_fresh_session(session).map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(player).map_err(debug)?;
        let origin_snapshot = runtime.initialize_pinned_test_position(deps.actor, local(origin)).map_err(debug)?;
        let blocker = runtime.reserve_fresh_session(GameSessionId::decode(&id(87)).map_err(debug)?).map_err(debug)?;
        let blocker = runtime.commit_fresh_session(blocker).map_err(debug)?;
        runtime.initialize_pinned_test_position(blocker, local(portal.destination)).map_err(debug)?;
        let no_doors = crate::map::floor::BundleDoors(map.facts().doors());
        let enter = crate::map::floor::prepare_quest_callback_teleport(
            &runtime, &cells, deps.actor, session, origin_snapshot, local(portal.position), false, &no_doors,
        ).map_err(debug)?;
        let entered = runtime.commit_source_step(enter).map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner.reset_epoch = epoch;
        deps.initialize(&owner).await;
        let fence = owner.current_quest_fence(session).await.map_err(|()| "session fence")?.ok_or("session fence")?;
        owner.runtime.lock().await.bind_attacker_lease(
            deps.actor, session, crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                fence.character_lease_generation,
            ).map_err(debug)?,
        ).map_err(debug)?;
        let permit = owner.spell_lane_permit().await.map_err(debug)?;
        assert_eq!(owner.daily_variant_step(&permit, deps.actor, session, origin_snapshot, entered).await.ok_or("movement settlement")?.position(), local(origin));
        let recorded: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_daily_variant_entries),
             (SELECT count(*) FROM game_daily_variant_warpath),
             (SELECT coalesce(sum(visits),0)::bigint FROM game_daily_variant_spider_progress)",
        ).fetch_one(&h.pool).await?;
        assert_eq!(recorded, (0, 0, 0));
        drop(permit);
        if revisit {
            // variant-recipes.json:5 places the exit north of the landing and
            // returns the player one southward step from the guarded entrance.
            use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, North, South};
            use super::engworldchg_journals_fixtures::step;
            let exit = definition.variants.iter().flat_map(|v| &v.portals)
                .find(|p| p.exit).ok_or("Warpath exit")?;
            owner.runtime.lock().await.remove_test_actor(blocker).map_err(debug)?;
            let mut player = deps.admitted;
            player.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
            player.item_fence = Some(fence.item_fence());
            for (command, direction, destination, refused) in [
                (1, East, portal.destination, 0),
                (2, North, exit.destination, 0),
                (3, South, exit.destination, 1),
            ] {
                step(&owner, &mut player, command, direction).await?;
                let at = owner.runtime.lock().await.read_actor_position(deps.actor).map_err(debug)?;
                assert_eq!(at.position(), local(destination), "portal step {command}");
                let attempts: (i64, i64) = sqlx::query_as(
                    "SELECT count(*) FILTER (WHERE admitted), count(*) FILTER (WHERE NOT admitted)
                     FROM game_daily_variant_entries"
                ).fetch_one(&h.pool).await?;
                assert_eq!(attempts, (1, refused));
            }
            let clocks:i64 = sqlx::query_scalar("SELECT count(*) FROM game_daily_variant_warpath WHERE last_entry_attempt_ms>0")
                .fetch_one(&h.pool).await?;
            assert_eq!(clocks, 1);
            eprintln!("POSTGRES_CASE_COMPLETED warpath_portal_exit_and_cooldown");
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

fn local((x,y,z): Position) -> MovementLocalPosition {
    MovementLocalPosition { x: i32::from(x), y: i32::from(y), floor: i16::from(z) }
}

fn passage_bundle(definition: &variants::Definition, origin: Position) -> TestResult<(Vec<u8>, crate::map::BundlePins)> {
    let (bytes, pins) = boot::tests::bundle();
    let mut data = bundle::read(&bytes)?;
    let mut ground = data.manifest.palette.iter()
        .find(|entry| entry.key == "terrain:grass").ok_or("test ground")?.clone();
    data.manifest.palette = vec![ground.clone()];
    // The source Spider Nest layer replaces the entire entrance tile with this ground.
    ground.key = "oteryn:terrain.tibia.i432".into();
    ground.id = 1;
    data.manifest.palette.push(ground);
    // The open Spider Nest lays the first three grounds on its landing, and the Warpath the others.
    for (id, item) in [(2, 4517), (3, 4524), (4, 355), (5, 9524), (6, 9529), (7, 9531)] {
        let mut ground = data.manifest.palette[1].clone();
        ground.key = format!("oteryn:terrain.tibia.i{item}");
        ground.id = id;
        data.manifest.palette.push(ground);
    }
    let positions: BTreeSet<_> = definition.inactive_tiles.iter().map(|t| t.position)
        .chain(definition.variants.iter().flat_map(|v| {
            v.tiles.iter().map(|t| t.position).chain(v.spawns.iter().map(|s| s.position))
                .chain(v.npcs.iter().map(|n| n.position)).chain(v.barriers.iter().copied())
                .chain(v.portals.iter().flat_map(|p| [p.position, p.destination]))
        })).chain([origin]).collect();
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for &(x,y,z) in &positions {
        groups.entry((-z,y/32,x/32)).or_default().push(sector::Tile {
            x,y,flags:0,house:0,zones:vec![],
            items:vec![sector::Item { palette:0,depth:0,attrs:Default::default() }],
        });
    }
    data.manifest.world = bundle::Extent {
        min_x: positions.iter().map(|p| p.0).min().ok_or("x minimum")?,
        min_y: positions.iter().map(|p| p.1).min().ok_or("y minimum")?,
        max_x: positions.iter().map(|p| p.0).max().ok_or("x maximum")? + 1,
        max_y: positions.iter().map(|p| p.1).max().ok_or("y maximum")? + 1,
        floors: positions.iter().map(|p| -p.2).collect::<BTreeSet<_>>().into_iter().collect(),
    };
    let mut sectors: Vec<_> = groups.into_iter().map(|((floor,sy,sx),mut tiles)| {
        tiles.sort_by_key(|t| (t.y,t.x));
        bundle::Sector { floor,sy,sx,tiles }
    }).collect();
    sectors.sort_by_key(bundle::order);
    Ok((oteryn_world_bundle_compiler::bundle::write_with_npcs(
        &data.manifest,&sectors,&Default::default(),&Default::default(),
    )?, pins))
}
