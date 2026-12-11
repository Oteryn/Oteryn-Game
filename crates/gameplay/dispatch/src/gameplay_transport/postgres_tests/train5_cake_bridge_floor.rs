//! Cake bridge floor facts through terrain refresh and the world-map wire view.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition, NodeId};
use crate::gameplay_transport::item_view::{ItemViewContinuity, SessionItemView};
use crate::gameplay_transport::world_map::{MapViewSource, SessionMapView};
use crate::map::boot::{BootPins, BundleWorld};
use crate::map::overlay::TilePos;
use crate::map::view::{self, MapEntryKey, MapFacts};
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_map::{MapOrigin, MapTile, decode_world_map_snapshot};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use oteryn_world_bundle::{
    bundle,
    sector::{Item, SECTOR_SIZE, Tile},
};

#[test]
fn train5_cake_bridge_projects_native_floor_facts() -> TestResult {
    scenario(false)
}

#[test]
fn train5_cake_bridge_replay_and_cleanup_restore_stack() -> TestResult {
    scenario(true)
}

fn scenario(reconstruct: bool) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            run(async move |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "train5_cake_bridge", true, false)
                        .await?;
                eprintln!(
                    "train5 cake bridge PostgreSQL fixture ready (reconstruct={reconstruct})"
                );
                let result = exercise(&h, reconstruct).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
            .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "Cake bridge thread panicked")??;
    Ok(())
}

async fn exercise(h: &Harness, reconstruct: bool) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            deps.admitted.world_id,
            None,
        );
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let index = native.item_index().ok_or("Item index")?;
    // Crystal a_piece_of_cake_config.lua:249-255. The two outer columns are rails.
    let start = position(33303, 32060);
    let world = bridge_world(start, native)?;
    let local_start = MovementLocalPosition {
        x: i32::from(start.x),
        y: i32::from(start.y),
        floor: 7,
    };
    let cells = world
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        pin.qualified_room(),
        &world,
        deps.admitted.world_id,
        &cells,
    )?;
    let frame_digest = room.frame_binding().digest();
    let content_pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        frame_digest,
        room.map_revision_digest(),
        (local_start.x, local_start.y, local_start.floor),
    );
    deps.runtime = tokio::sync::Mutex::new(
        ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            content_pin,
        )
        .map_err(debug)?,
    );
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells =
        crate::gameplay_transport::activity_runtime::SharedOwner::Borrowed(&cells);
    owner.reset_epoch = 1;
    let map = owner.bundle_map().ok_or("bundle map")?;
    let bundle = map.overlay.base().digest();
    let world_id = owner.world_id.as_bytes().as_slice();
    let channel_id = owner.channel_id.as_bytes().as_slice();
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world_id).bind(channel_id).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(world_id).bind(channel_id).bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice()).bind(frame_digest.as_slice())
        .execute(&h.pool).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,$3,$4,$5,$6,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2026-02-21 05:00:00+00','2026-02')")
        .bind(world_id).bind(bundle.as_slice()).bind(world.map_revision())
        .bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice())
        .bind(frame_digest.as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    let original = snapshot(map, &world)?;
    for (tile, wire, walkable) in &original {
        assert_eq!(
            tile.entries.len(),
            2,
            "original ground and stack at {:?}",
            tile.pos
        );
        assert_eq!(wire.ground_speed, 0, "original floor at {:?}", tile.pos);
        assert!(!walkable, "original collision at {:?}", tile.pos);
    }
    owner.refresh_terrain_tools().await;
    assert_eq!(snapshot(map, &world)?, original);

    // Seed the completed phase-one contribution totals. The normal stage-two
    // trigger and Channel projection still run, with all their own checks.
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "ALTER TABLE game_cake_world_progress DISABLE TRIGGER game_cake_progress_admission",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_cake_world_progress VALUES(encode($1,'hex')::uuid,2026,200,200)")
        .bind(world_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("ALTER TABLE game_cake_world_progress ENABLE TRIGGER game_cake_progress_admission")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let stage: i16 = sqlx::query_scalar("SELECT stage FROM game_cake_phases WHERE world_id=encode($1,'hex')::uuid AND event_year=2026")
        .bind(world_id).fetch_one(&h.pool).await?;
    assert_eq!(stage, 2);
    owner.refresh_terrain_tools().await;
    let installed = snapshot(map, &world)?;
    let mut revisions = std::collections::BTreeMap::new();
    for (tile, wire, walkable) in &installed {
        let [entry] = tile.entries.as_slice() else {
            return Err(format!(
                "bridge replaces the entire original stack at {:?}",
                tile.pos
            )
            .into());
        };
        let item = if matches!(tile.pos.x, 33300 | 33306) {
            12113
        } else {
            48227
        };
        let reference = index
            .definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{item}"),
                "definition-r1",
            )
            .ok_or("canonical bridge definition")?;
        assert_eq!(
            entry.facts.definition,
            MapDefinition::Item(reference),
            "{:?}",
            tile.pos
        );
        assert_eq!(entry.facts.appearance_id, item);
        let [wire_item] = wire.items.as_slice() else {
            return Err(format!("duplicate bridge stack in map view at {:?}", tile.pos).into());
        };
        assert_eq!(wire_item.definition, MapDefinition::Item(reference));
        assert_eq!(wire_item.appearance_id, item);
        if item == 48227 && !reconstruct {
            assert_eq!(wire.ground_speed, 150, "bridge floor at {:?}", tile.pos);
        }
        assert!(*walkable, "{:?} must be walkable", tile.pos);
        assert!(!entry.facts.pickupable);
        let MapEntryKey::Base(key) = entry.source.key() else {
            return Err("bridge placement must be revision-keyed".into());
        };
        let revision = map.facts.object_revision(key);
        assert!(revision > 0);
        revisions.insert(key, revision);
    }
    if !reconstruct {
        return Ok(());
    }
    owner.refresh_terrain_tools().await;
    assert_eq!(snapshot(map, &world)?, installed);
    for (&key, &revision) in &revisions {
        assert_eq!(map.facts.object_revision(key), revision);
    }

    // Rebuild the scoped map and admission owner against the same durable state.
    let rebuilt_world = bridge_world(start, native)?;
    let rebuilt_cells = rebuilt_world
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells =
        crate::gameplay_transport::activity_runtime::SharedOwner::Borrowed(&rebuilt_cells);
    owner.reset_epoch = 1;
    let map = owner.bundle_map().ok_or("rebuilt bundle map")?;
    assert_eq!(snapshot(map, &rebuilt_world)?, original);
    owner.refresh_terrain_tools().await;
    let replayed = snapshot(map, &rebuilt_world)?;
    assert_eq!(replayed, installed);
    for (&key, &revision) in &revisions {
        assert_eq!(map.facts.object_revision(key), revision);
    }

    // Simulate the event-end date within this fixture's reset scope, so the
    // original live map must restore in place and advance its object revisions.
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "ALTER TABLE game_world_reset_epochs DISABLE TRIGGER game_world_reset_epochs_immutable",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE game_world_reset_epochs SET activated_at='2026-02-27 05:00:00+00' WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=1")
        .bind(world_id).execute(&mut *tx).await?;
    sqlx::query(
        "ALTER TABLE game_world_reset_epochs ENABLE TRIGGER game_world_reset_epochs_immutable",
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let mut restored = original;
    for (tile, wire, _) in &mut restored {
        for item in &mut wire.items {
            if let MapOrigin::BaseOrdinal {
                ordinal,
                object_revision,
            } = &mut item.origin
            {
                let key = view::placement_key(tile.pos, *ordinal).ok_or("restored placement")?;
                let revision = revisions
                    .get(&key)
                    .ok_or("restored placement lacks a bridge revision")?;
                *object_revision = revision + 1;
            }
        }
    }
    owner.refresh_terrain_tools().await;
    assert_eq!(snapshot(map, &rebuilt_world)?, restored);
    owner.refresh_terrain_tools().await;
    assert_eq!(snapshot(map, &rebuilt_world)?, restored);
    for (_, wire, _) in replayed {
        if (33301..=33305).contains(&wire.position.x) {
            assert_eq!(
                wire.ground_speed, 150,
                "replayed bridge floor at {:?}",
                wire.position
            );
        }
    }
    for (key, revision) in revisions {
        assert_eq!(map.facts.object_revision(key), revision + 1);
    }
    Ok(())
}

fn position(x: u16, y: u16) -> TilePos {
    TilePos { x, y, floor: -7 }
}

type TileSnapshot = (view::ComposedTile, MapTile, bool);

fn snapshot(
    map: &crate::map::boot::BundleMap,
    world: &BundleWorld,
) -> TestResult<Vec<TileSnapshot>> {
    let facts = map.facts.pinned();
    let source = MapViewSource {
        overlay: &map.overlay,
        facts: &facts,
        content_generation: [1; 32],
        reset_epoch: 1,
    };
    let actor = ActorPosition {
        x: 33303,
        y: 32055,
        floor: -7,
    };
    let mut items = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
    let domain = SessionMapView::default()
        .snapshot(&mut items, &source, actor)
        .map_err(debug)?;
    let wire = decode_world_map_snapshot(&domain.payload).map_err(debug)?;
    (33300..=33306)
        .flat_map(|x| (32052..=32059).map(move |y| position(x, y)))
        .map(|pos| {
            let tile = view::compose_tile(&map.overlay, &map.facts, pos)
                .map_err(debug)?
                .ok_or("missing composed bridge tile")?;
            let sent = wire
                .tiles
                .iter()
                .find(|sent| {
                    sent.position.x == i32::from(pos.x)
                        && sent.position.y == i32::from(pos.y)
                        && sent.position.floor == -i16::from(pos.floor)
                })
                .ok_or_else(|| format!("missing bridge tile in map view at {pos:?}"))?;
            Ok((tile, sent.clone(), world.enterable(pos)))
        })
        .collect()
}

fn bridge_world(
    start: TilePos,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<BundleWorld> {
    let (bytes, mut pins) = crate::map::boot::tests::bundle();
    let mut manifest = bundle::read(&bytes)?.manifest;
    manifest.world = bundle::Extent {
        min_x: 33300,
        min_y: 32052,
        max_x: 33307,
        max_y: 32061,
        floors: vec![start.floor],
    };
    // Give the original nonwalkable ground zero stored speed and put a separate
    // original item over it, so both placements must be restored.
    manifest
        .palette
        .get_mut(1)
        .and_then(|entry| entry.terrain.as_mut())
        .ok_or("original ground profile")?
        .ground_speed = Some(0);
    manifest.palette.truncate(2);
    let stack_key = "oteryn:item.tibia.i3031";
    let stack_ref = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", stack_key, "definition-r1"))
        .ok_or("original stack item definition")?;
    manifest.palette.push(bundle::PaletteEntry {
        key: stack_key.into(),
        family: bundle::Family::Item,
        id: stack_ref.get() - 1,
        terrain: None,
    });
    let tile = |x, y, palette: &[u32]| Tile {
        x,
        y,
        flags: 0,
        house: 0,
        zones: Vec::new(),
        items: palette
            .iter()
            .map(|&palette| Item {
                palette,
                depth: 0,
                attrs: Default::default(),
            })
            .collect(),
    };
    let mut tiles: Vec<_> = (32052..=32059)
        .flat_map(|y| (33300..=33306).map(move |x| tile(x, y, &[1, 2])))
        .collect();
    tiles.push(tile(start.x, start.y, &[0]));
    let bytes = oteryn_world_bundle::writer::write(
        &manifest,
        &[bundle::Sector {
            floor: start.floor,
            sx: start.x / SECTOR_SIZE,
            sy: start.y / SECTOR_SIZE,
            tiles,
        }],
        &Default::default(),
    )?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start,
        },
        crate::foundation::WorldId::decode(&id(42)).map_err(debug)?,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |key| crate::map::boot::native_item_definition(Some(native), key),
    )
    .map_err(debug)
}
