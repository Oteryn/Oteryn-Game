//! Twisted Waters stops at the shared contribution threshold. A deposit
//! currently removes a lake placement for the rest of the channel's epoch.
use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, id, run},
    prepare_current_session,
};
use crate::durability::world_event::changes;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::{
    connection::{FreshAdmissionAuthority, UseCommand},
    item_view::ItemKey,
};
use crate::map::view::MapFacts;
use oteryn_gameplay_items::fishing::{FISHING_ROD, WORM};
use oteryn_gameplay_world_change::{
    contribution::{CORPSE, CORPSE_POLLUTION, LakeState},
    owner::ContributionKind,
};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
};
use std::time::Instant;

#[test]
fn corpse_deposit_consumes_lake_tile_until_save() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::scenario_thread::run_with_stack("twisted_waters", 256 << 20, scenario);
    eprintln!(
        "POSTGRES_CASE_COMPLETED twisted_waters duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "twisted_waters", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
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
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;

        let world = deps.admitted.world_id;
        let session = deps.admitted.game_session_id;
        let catalogue: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/encounters/world-changes/owner-catalogue.json"
        ))?;
        let row = catalogue["entries"]
            .as_array()
            .ok_or("world changes")?
            .iter()
            .find(|r| r["quest"] == "oteryn:quest.authored.twisted_waters_world_change")
            .ok_or("Twisted Waters")?;
        let binding = &row["binding"];
        assert_eq!(row["trigger"]["threshold"], CORPSE_POLLUTION);
        let bounds: [u16; 5] = serde_json::from_value(binding["lake_bounds"].clone())?;
        let (bytes, boot_pins) = shoreline(bounds)?;
        let start = boot_pins.start;
        // A World reset epoch refuses a later content cutover (0148): activate first, as the
        // World is activated before its first server save.
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        let map_revision = boot_pins.map_revision.clone();
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;

        super::item_look_fixtures::seed_main_backpack(
            &harness,
            &[(FISHING_ROD, 1), (WORM, 2), (CORPSE, 1), (CORPSE, 1)],
        )
        .await?;
        let epoch = 1;
        save(&harness, world, epoch, &map_revision).await?;
        let day = harness
            .root
            .world_changes(world, epoch)
            .await?
            .ok_or("first day")?;
        assert_eq!(day.lake_state, LakeState::Clean);
        let checked = crate::map::boot::check(bytes, boot_pins)
            .map_err(debug)?
            .with_daily_map(crate::map::daily::DailyMap {
                lake_state: Some(day.lake_state),
                seed: native.source_digest(),
                fungus: false,
                grimvale_full_moon: false,
                items: vec![],
                trader: None,
                variants: None,
                recipes: Default::default(),
                lumberjack: false,
                thornfire_stage: 0,
                seasonal_items: vec![],
                rotating_spawns: None,
                unavailable_variants: vec![],
            });
        let map = checked
            .boot(deps.admitted.world_id, deps.admitted.channel_id, |key| {
                crate::map::boot::native_item_definition(Some(native), key)
            })
            .map_err(debug)?;
        let cells = map
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (
                i32::from(start.x),
                i32::from(start.y),
                -i16::from(start.floor),
            ),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            content_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: i32::from(start.x),
                    y: i32::from(start.y),
                    floor: -i16::from(start.floor),
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.reset_epoch = epoch;
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let mut placement = map.base().digest().to_vec();
        let target_pos = crate::map::overlay::TilePos {
            x: start.x + 1,
            y: start.y - 1,
            floor: start.floor,
        };
        placement.extend_from_slice(
            &crate::map::view::placement_key(target_pos, 0)
                .ok_or("target placement")?
                .to_be_bytes(),
        );
        let target = WorldObjectTarget {
            placement,
            expected_revision: 0,
        };

        let use_item =
            async |source: u8, command_id: u64, intent: UseIntent| -> TestResult<UseDisposition> {
                let result = owner
                    .use_craft(
                        deps.actor,
                        UseCommand {
                            game_session_id: session,
                            command_id,
                            item_fence: Some(fence),
                        },
                        intent,
                        Some(ItemKey::Instance(id(source))),
                        None,
                    )
                    .await
                    .ok_or("lake USE")?;
                Ok(result.disposition)
            };
        let cast = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::new(3).ok_or("rod")?),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(target.clone())),
            use_with_position: None,
        };
        let key = crate::map::view::placement_key(target_pos, 0).ok_or("water")?;
        let live = owner.bundle_map().ok_or("map")?;
        let tile = crate::map::view::compose_tile(&live.overlay, &live.facts.pinned(), target_pos)
            .map_err(debug)?
            .ok_or("lake")?;
        assert_eq!(tile.entries.len(), 1);
        assert_eq!(
            tile.entries[0].source.key(),
            crate::map::view::MapEntryKey::Base(key)
        );
        assert_eq!(
            tile.entries[0].facts.appearance_id,
            LakeState::Clean.water()
        );
        assert_eq!(
            use_item(71, 1, cast.clone()).await?,
            UseDisposition::NothingToUse
        );
        let deposit = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::new(2).ok_or("corpse")?),
            ..cast.clone()
        };
        assert_eq!(use_item(73, 2, deposit).await?, UseDisposition::Committed);
        owner.refresh_terrain_tools().await;
        let facts = live.facts.pinned();
        assert!(facts.base_hidden(key));
        assert!(
            crate::map::view::compose_tile(&live.overlay, &facts, target_pos)
                .map_err(debug)?
                .is_none()
        );
        // A fresh command with a second corpse and the current revision still fails.
        let revision = facts.object_revision(key);
        assert_eq!(revision, 1);
        drop(facts);
        let retry = UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::new(1).ok_or("second corpse")?),
            use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                expected_revision: revision,
                ..target
            })),
            ..cast
        };
        assert_eq!(use_item(74, 3, retry).await?, UseDisposition::StaleState);
        let quantities: Vec<(String, i64)> = sqlx::query_as(
            "SELECT definition_production_key,quantity FROM game_item_instances
             WHERE definition_production_key IN ($1,$2) ORDER BY definition_production_key,quantity",
        )
        .bind(CORPSE)
        .bind(WORM)
        .fetch_all(&harness.pool)
        .await?;
        assert_eq!(
            quantities,
            vec![
                (WORM.to_owned(), 2),
                (CORPSE.to_owned(), 0),
                (CORPSE.to_owned(), 1)
            ]
        );
        let mut tx = harness.pool.begin().await?;
        assert_eq!(
            changes::tally(&mut tx, world, epoch, ContributionKind::Corpses).await?,
            1
        );
        tx.commit().await?;
        let records: (i64, i64) = sqlx::query_as(
            "SELECT count(*),sum(jsonb_array_length(outputs))::bigint FROM game_item_craft_records",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(records, (1, 0));
        assert_eq!(
            harness
                .root
                .world_changes(world, epoch)
                .await?
                .ok_or("before save")?
                .lake_state,
            LakeState::Clean
        );
        drop(owner);
        save(&harness, world, epoch + 1, &map_revision).await?;
        assert_eq!(
            harness
                .root
                .world_changes(world, epoch + 1)
                .await?
                .ok_or("next save")?
                .lake_state,
            LakeState::Clean
        );
        drop(deps);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

async fn save(
    h: &Harness,
    world: crate::foundation::WorldId,
    epoch: u64,
    map_revision: &str,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
        SELECT world_id,$4::bigint,$2,$3,server_artifact_digest,client_artifact_digest,frame_binding_digest,
               'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z'::timestamptz+($4::bigint * interval '1 day'),'2031-06'
        FROM game_content_activations WHERE world_id=encode($1,'hex')::uuid AND activation_sequence=1")
        .bind(world.as_bytes().as_slice()).bind([1u8;32].as_slice()).bind(map_revision).bind(i64::try_from(epoch)?).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,$2::bigint) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=excluded.reset_epoch")
.bind(world.as_bytes().as_slice()).bind(i64::try_from(epoch)?).execute(&mut *tx).await?;
    changes::finalize_reset_for_test(&mut tx, world, epoch).await?;
    tx.commit().await?;
    Ok(())
}

// Like source_world_crop, retain the B3 palette and tile attributes, but
// return the checked inputs so the actual daily projection runs at boot.
fn shoreline(
    [west, north, east, south, z]: [u16; 5],
) -> TestResult<(Vec<u8>, crate::map::boot::BootPins)> {
    use crate::map::overlay::TilePos;
    use oteryn_world_bundle::bundle;
    use oteryn_world_bundle_compiler::{
        b3,
        compile::{KeyResolver, Resolution},
        source,
    };
    let minimum = TilePos {
        x: west,
        y: north,
        floor: -i8::try_from(z)?,
    };
    let maximum = TilePos {
        x: east,
        y: south,
        ..minimum
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let index = serde_json::from_slice(&std::fs::read(
        root.join("content/world/placements/index.json"),
    )?)?;
    let project = source::Project {
        index,
        regions: Vec::new(),
        families: Default::default(),
    };
    let (registry, palette) = source::registry(&root, &project)?;
    let source_floor = -i16::from(minimum.floor);
    let path = format!(
        "content/world/placements/region-z{source_floor:02}-x{}-y{}.b3",
        minimum.x / 256,
        minimum.y / 256
    );
    let raw = std::fs::read(root.join(path))?;
    let mut budget = bundle::BUNDLE_BUDGET;
    let region = b3::decode_region(&raw, bundle::TILE_LIMITS, &mut budget)?;
    let (bytes, mut pins) = crate::map::boot::tests::bundle();
    let mut data = bundle::read(&bytes)?;
    data.manifest.palette.clear();
    let mut remap = std::collections::BTreeMap::new();
    let mut sectors = Vec::new();
    for (sx, sy, tiles) in region.sectors {
        let mut kept = Vec::new();
        for mut tile in tiles {
            if !(minimum.x..=maximum.x).contains(&tile.x)
                || !(minimum.y..=maximum.y).contains(&tile.y)
            {
                continue;
            }
            for item in &mut tile.items {
                if item.attrs.teleport.is_some() {
                    return Err("source crop requires teleport-family compilation".into());
                }
                let mapped = if let Some(mapped) = remap.get(&item.palette) {
                    *mapped
                } else {
                    let key = palette
                        .get(usize::try_from(item.palette)?)
                        .ok_or("source palette")?;
                    let Resolution::Resolved(family, id) = registry.resolve(key) else {
                        return Err(format!("unresolved source item {key}").into());
                    };
                    let mapped = u32::try_from(data.manifest.palette.len())?;
                    data.manifest.palette.push(bundle::PaletteEntry {
                        key: key.clone(),
                        family,
                        id,
                        terrain: registry.terrain(key)?,
                    });
                    remap.insert(item.palette, mapped);
                    mapped
                };
                item.palette = mapped;
            }
            kept.push(tile);
        }
        if !kept.is_empty() {
            sectors.push(bundle::Sector {
                floor: minimum.floor,
                sx,
                sy,
                tiles: kept,
            });
        }
    }
    if sectors.is_empty() {
        return Err("source crop contains no tiles".into());
    }
    data.manifest.world = bundle::Extent {
        min_x: minimum.x,
        min_y: minimum.y,
        max_x: maximum.x.checked_add(1).ok_or("crop x")?,
        max_y: maximum.y.checked_add(1).ok_or("crop y")?,
        floors: vec![minimum.floor],
    };

    let water = |t: &oteryn_world_bundle::sector::Tile| {
        t.items.first().is_some_and(|i| {
            let k = &data.manifest.palette[i.palette as usize].key;
            k.rsplit_once(".i")
                .and_then(|(_, id)| id.parse::<u16>().ok())
                .is_some_and(|v| {
                    (LakeState::Dirty.water()..=LakeState::Stinking.water()).contains(&v)
                })
        })
    };
    let tiles: std::collections::BTreeMap<_, _> = sectors
        .iter()
        .flat_map(|s| &s.tiles)
        .map(|t| ((t.x, t.y), t))
        .collect();
    let sources = tiles.values().filter(|t| water(t)).count();
    assert!(u64::try_from(sources)? < CORPSE_POLLUTION);
    eprintln!("Twisted Waters lake placements={sources} required={CORPSE_POLLUTION}");
    // Solid borders line the banks. This islet is the only dry tile that touches the water.
    let start = TilePos {
        x: 32615,
        y: 32651,
        ..minimum
    };
    assert!(tiles.get(&(start.x, start.y)).is_some_and(|t| !water(t)));
    assert!(
        tiles
            .get(&(start.x + 1, start.y - 1))
            .is_some_and(|next| water(next) && next.items.len() == 1)
    );
    let bytes = oteryn_world_bundle::writer::write(&data.manifest, &sectors, &Default::default())?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;

    Ok((
        bytes,
        crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start,
        },
    ))
}
