use super::*;
use oteryn_session::ActorPosition;
use oteryn_session::world_map::{MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader};
use std::num::NonZeroU32;

#[test]
fn review_live_map_skips_unrepresentable_projected_tiles() -> Result<(), BatchError> {
    let origin = ActorPosition {
        x: i32::MAX,
        y: i32::MAX,
        floor: 6,
    };
    for position in [
        ActorPosition {
            x: origin.x,
            y: origin.y - 1,
            floor: 7,
        },
        ActorPosition {
            x: origin.x - 1,
            y: origin.y,
            floor: 7,
        },
    ] {
        let snapshot = WorldMapViewSnapshot {
            header: MapViewHeader {
                origin,
                content_generation: [0; 32],
                bundle_digest: [0; 32],
                reset_epoch: 1,
                first_visible_floor: 6,
            },
            tiles: vec![MapTile {
                position,
                items: vec![MapItem {
                    definition: MapDefinition::Item(NonZeroU32::MIN),
                    count: 1,
                    sub_type: 0,
                    origin: MapOrigin::DisplayOnly,
                    appearance_id: 0,
                }],
                more: false,
                ground_speed: 100,
            }],
        };
        use oteryn_session::world_map::{decode_world_map_snapshot, encode_world_map_snapshot};
        let payload = encode_world_map_snapshot(&snapshot).map_err(|_| BatchError::InvalidView)?;
        let snapshot = decode_world_map_snapshot(&payload).map_err(|_| BatchError::InvalidView)?;
        let mut view = crate::play::PlayView::new(
            oteryn_renderer::TileCoord::new(origin.x - 32, origin.y - 32),
            origin.floor,
            &[],
        )?;
        view.set_live_map(&snapshot)?;
        let mut world = World::from_live_map(&snapshot, None)?;
        assert!(world.floor_tile(7, i32::MIN, i32::MIN).is_none());
        world.animations = std::sync::Arc::from([TileAnimation {
            position,
            elevation: 0,
            lying: [0; 2],
            items: Vec::new(),
        }]);
        assert!(world.animated_at(std::time::Instant::now()).is_none());
    }
    Ok(())
}

/// Ground that was seen before is in the cells already, whatever the next step shows.
#[test]
fn a_step_over_known_ground_changes_no_cell() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let window = |x: i32| WorldMapViewSnapshot {
        header: MapViewHeader {
            origin: ActorPosition {
                x,
                y: 200,
                floor: 7,
            },
            content_generation: [0; 32],
            bundle_digest: [0; 32],
            reset_epoch: 1,
            first_visible_floor: 7,
        },
        tiles: (x - 3..=x + 3)
            .map(|x| MapTile {
                position: ActorPosition {
                    x,
                    y: 200,
                    floor: 7,
                },
                items: vec![MapItem {
                    definition: MapDefinition::Item(NonZeroU32::MIN),
                    count: 1,
                    sub_type: 0,
                    origin: MapOrigin::DisplayOnly,
                    appearance_id: 4526,
                }],
                more: false,
                ground_speed: 100,
            })
            .collect(),
    };
    let builtin = World::builtin()?;
    let mut store = CellStore::new(builtin.atlas());
    let first = World::resolve_from(&root, &window(100), Some(&mut store))?;
    let next = World::resolve_from(&root, &window(101), Some(&mut store))?;
    assert!(first.own_atlas().is_none());
    assert!(
        first
            .tile(102, 200)
            .is_some_and(|tile| !tile.under.is_empty())
    );
    assert_eq!(first.tile(102, 200), next.tile(102, 200));
    let revision = store.revision();
    for x in [100, 101, 100] {
        World::resolve_from(&root, &window(x), Some(&mut store))?;
    }
    assert_eq!(store.revision(), revision);
    Ok(())
}

#[test]
fn animation_durations_preserve_stack_order_and_transparent_phases() {
    let first = Draw {
        cell: 4,
        offset: [-8, -16],
    };
    let second = Draw {
        cell: 5,
        offset: [-8, -16],
    };
    let top = Draw {
        cell: 6,
        offset: [0, 0],
    };
    let animation = TileAnimation {
        position: ActorPosition {
            x: 100,
            y: 200,
            floor: 7,
        },
        elevation: 24,
        lying: [1, 0],
        items: vec![
            ItemAnimation {
                hovered: true,
                over: false,
                ground: true,
                flat: true,
                frames: vec![(100, vec![first]), (300, vec![second])],
            },
            ItemAnimation {
                hovered: false,
                over: false,
                ground: false,
                flat: false,
                frames: vec![(100, vec![top])],
            },
            ItemAnimation {
                hovered: false,
                over: true,
                ground: false,
                flat: false,
                frames: vec![(100, vec![top]), (200, vec![])],
            },
        ],
    };
    let before = animation.sample(99);
    assert_eq!(before.under, [first, top]);
    assert_eq!(before.over, [top]);
    assert_eq!(before.hovered, [first]);
    assert_eq!((before.flat, before.ground, before.lying), (1, 1, [1, 0]));
    let boundary = animation.sample(100);
    assert_eq!(boundary.under, [second, top]);
    assert!(boundary.over.is_empty());
    assert_eq!(boundary.elevation, 24);
    assert_eq!(boundary.hovered, [second]);
    assert_eq!(animation.sample(399).under, [second, top]);
    assert_eq!(animation.sample(400).under, [first, top]);
    assert_eq!(animation.sample(1200), animation.sample(0));
    assert_eq!(animation.sample(1_200_000_100), boundary);
}

/// `Tile::checkForDetachableThing`: the uppermost common item, else the uppermost bottom item,
/// else the uppermost top item.
#[test]
fn one_item_of_a_tile_lights_up_under_the_pointer() {
    for (items, lit) in [
        (&[(0, false), (3, true), (3, true), (4, true)][..], Some(2)),
        (&[(0, false), (2, true), (3, true), (3, false)], Some(2)),
        (&[(0, false), (2, true), (2, true), (3, false)], Some(2)),
        (&[(0, false), (2, false), (4, true)], Some(2)),
        (&[(0, false), (1, false)], None),
    ] {
        assert_eq!(hovered_item(items.iter().copied()), lit, "{items:?}");
    }
}

#[test]
fn dense_visible_floors_keep_deepest_draws_within_one_batch() -> Result<(), BatchError> {
    use crate::scene::Scene;
    use oteryn_renderer::{MAX_BATCH_QUADS, TileCoord};
    use std::sync::Arc;
    let mut world = World::builtin()?;
    world.center = (100, 200, 8);
    for floor in 8..=10 {
        let shift = i32::from(8 - floor);
        for y in 195..=205 {
            for x in 93..=107 {
                world.insert_floor_tile(
                    ActorPosition {
                        x: x + shift,
                        y: y + shift,
                        floor,
                    },
                    crate::map::MapTile {
                        under: vec![
                            Draw {
                                cell: if floor == 10 {
                                    MARKER_CELL
                                } else {
                                    TARGET_CELL
                                },
                                offset: [0, 0]
                            };
                            MAX_TILE_DRAWS
                        ],
                        ..crate::map::MapTile::default()
                    },
                );
            }
        }
    }
    let mut scene = Scene::centered_on(
        Arc::new(world),
        Some(TileCoord::new(0, 0)),
        TileCoord::new(100, 200),
        StepDir::South,
        &[],
    )?;
    assert_eq!(scene.sprites().len(), MAX_BATCH_QUADS);
    let deep_uv = scene.atlas().uv_rect(MARKER_CELL)?;
    assert!(
        scene.sprites().instances()[..165 * MAX_TILE_DRAWS]
            .iter()
            .all(|quad| quad.uv == deep_uv)
    );
    scene.select_tile(TileCoord::new(100, 200))?;
    assert_eq!(scene.sprites().len(), MAX_BATCH_QUADS);
    assert_eq!(
        scene.sprites().instances().last().map(|quad| quad.uv),
        Some(scene.atlas().uv_rect(TARGET_CELL)?)
    );
    Ok(())
}

#[test]
fn live_appearance_uses_native_floor_and_server_placements_only() -> Result<(), String> {
    let position = ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    let mut map = WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [0; 32],
            bundle_digest: [0; 32],
            reset_epoch: 1,
            origin: position,
            first_visible_floor: 0,
        },
        tiles: vec![MapTile {
            position,
            items: vec![MapItem {
                definition: MapDefinition::Item(NonZeroU32::MIN),
                count: 1,
                sub_type: 0,
                origin: MapOrigin::BaseOrdinal {
                    ordinal: 0,
                    object_revision: 0,
                },
                appearance_id: 4526,
            }],
            more: false,
            ground_speed: 100,
        }],
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let world = World::resolve_live_map(&root, &map)?;
    assert_eq!(world.center(), (100, 200, 7));
    assert_eq!(world.tile_count(), 1);
    let tile = world.tile(100, 200).ok_or("live tile missing")?;
    assert!(
        tile.under
            .iter()
            .any(|draw| draw.cell >= BUILTIN_CELLS as u16)
    );
    assert!(world.tile(START.0, START.1).is_none());
    let mut upper = map.tiles[0].clone();
    upper.position = ActorPosition {
        x: 101,
        y: 201,
        floor: 6,
    };
    map.tiles.push(upper);
    let layered = World::resolve_live_map(&root, &map)?;
    assert_eq!(layered.tile_count(), 2);
    let upper = layered
        .floor_tile(6, 100, 200)
        .ok_or("upper floor missing")?;
    assert!(
        upper
            .under
            .iter()
            .any(|draw| draw.cell >= BUILTIN_CELLS as u16)
    );
    map.tiles.clear();
    let empty = World::resolve_live_map(&root, &map)?;
    assert_eq!(empty.tile_count(), 0);
    Ok(())
}

/// OTClient draws the pixels of a sprite as they are (`thingtype.cpp`), the opaque ones of a
/// ground too.
#[test]
fn a_ground_is_drawn_with_the_pixels_of_its_sprite() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut map = town_window(&[], (0, 0, 7));
    map.tiles = vec![MapTile {
        position: map.header.origin,
        items: vec![MapItem {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            count: 1,
            sub_type: 0,
            origin: MapOrigin::DisplayOnly,
            appearance_id: 4526,
        }],
        more: false,
        ground_speed: 100,
    }];
    let world = World::resolve_live_map(&root, &map)?;
    let origin = map.header.origin;
    let ground = world.tile(origin.x, origin.y).ok_or("the ground")?;
    let draw = ground.under.first().ok_or("its picture")?;

    let mut assets = LiveAssets::open(&root)?;
    let placement = Placement::at(origin.x, origin.y, i32::from(origin.floor));
    let frames = assets
        .index
        .resolve_frames(&assets.sheets, 4526, placement)?;
    let cell = frames
        .first()
        .and_then(|frame| frame.cells.first())
        .ok_or("the sprite")?;
    let sprite = assets
        .sheets
        .cell_rgba(cell.sprite_id, cell.cell_x, cell.cell_y)?;

    let atlas = world.atlas();
    let [u, v, ..] = atlas.uv_rect(draw.cell)?;
    let left = (u * atlas.width() as f32).round() as usize;
    let top = (v * atlas.height() as f32).round() as usize;
    let side = oteryn_client_domain::world::CELL_PX as usize;
    let drawn: Vec<u8> = (0..side)
        .flat_map(|row| {
            let at = ((top + row) * atlas.width() as usize + left) * 4;
            atlas.rgba()[at..at + 4 * side].iter().copied()
        })
        .collect();
    assert!(drawn == sprite, "the ground was changed");
    Ok(())
}

/// Every tile of the shipped World around Thais, for windows of real density.
fn town(root: &Path) -> Result<Vec<MapTile>, String> {
    use oteryn_client_assets::world::{
        Budget, MAX_REGION_BYTES, REGION_TILES, decode_region, palette_entry, read_capped,
        read_placement_index,
    };
    let index = read_placement_index(root)?;
    let (x, y) = TOWN;
    let window = (x - 32, x + 32, y - 32, y + 32);
    let mut budget = Budget {
        tiles: 1024 * 1024,
        entries: 1024 * 1024,
    };
    let mut tiles = Vec::new();
    for floor in 0..=9_u8 {
        for ry in window.2 / REGION_TILES..=window.3 / REGION_TILES {
            for rx in window.0 / REGION_TILES..=window.1 / REGION_TILES {
                let name = format!("region-z{floor:02}-x{rx:03}-y{ry:03}.b3");
                if !index
                    .regions
                    .iter()
                    .any(|entry| entry.path.ends_with(&name))
                {
                    continue;
                }
                let path = root.join("content/world/placements").join(&name);
                let data = read_capped(&path, MAX_REGION_BYTES)?;
                for tile in decode_region(&data, (floor, rx, ry), window, &mut budget)? {
                    let mut items = Vec::new();
                    for item in tile.items.iter().filter(|item| item.depth == 0) {
                        let id = palette_entry(&index.palette, item.palette, &name)?.source_item_id;
                        items.push(MapItem {
                            definition: MapDefinition::Item(NonZeroU32::MIN),
                            count: u32::from(item.attrs.count.unwrap_or(1)).max(1),
                            sub_type: u32::from(item.attrs.count.unwrap_or(0)),
                            origin: MapOrigin::DisplayOnly,
                            appearance_id: u16::try_from(id).map_err(|e| e.to_string())?,
                        });
                    }
                    if !items.is_empty() {
                        tiles.push(MapTile {
                            position: ActorPosition {
                                x: i32::from(tile.x),
                                y: i32::from(tile.y),
                                floor: i16::from(floor),
                            },
                            items,
                            more: false,
                            ground_speed: 100,
                        });
                    }
                }
            }
        }
    }
    tiles.sort_by_key(|tile| oteryn_session::world_map::tile_order(&tile.position));
    Ok(tiles)
}

const TOWN: (i32, i32) = (32369, 32241);

fn town_window(tiles: &[MapTile], (dx, dy, floor): (i32, i32, i16)) -> WorldMapViewSnapshot {
    let origin = ActorPosition {
        x: TOWN.0 + dx,
        y: TOWN.1 + dy,
        floor,
    };
    WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [0; 32],
            bundle_digest: [0; 32],
            reset_epoch: 1,
            origin,
            first_visible_floor: oteryn_session::world_map::first_visible_floor_start(floor),
        },
        tiles: tiles
            .iter()
            .filter(|tile| oteryn_session::world_map::in_window(origin, tile.position))
            .cloned()
            .collect(),
    }
}

#[test]
fn a_later_map_window_does_not_read_the_asset_pack_again() -> Result<(), Box<dyn std::error::Error>>
{
    let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let store = AssetStore::open_pinned(
        &shipped.join("content/assets/files"),
        &shipped.join(MANIFEST_PATH),
        MANIFEST_SHA256,
    )?;
    let catalog = Catalog::load(&store)?;
    let index = AppearanceIndex::load(&store, &catalog)?;
    let ground = index.get(4526).ok_or("ground appearance")?;
    let mut files = vec![
        "catalog-content.json".to_owned(),
        catalog.appearances_file().to_owned(),
    ];
    let sheets = SpriteSheets::new(store, catalog.clone());
    let mut sprites = ground.sprite_ids.clone();
    for direction in 0..4 {
        let outfit = index.resolve_outfit(&sheets, PLAYER_LOOK_TYPE, direction)?;
        sprites.extend(outfit.cells.iter().map(|cell| cell.sprite_id));
    }
    files.extend(
        sprites
            .into_iter()
            .filter_map(|id| Some(catalog.locate(id)?.file.clone())),
    );
    // A private asset root, so the files can disappear after the first window.
    let root = tempfile::tempdir()?;
    let pack = root.path().join("content/assets/files");
    std::fs::create_dir_all(&pack)?;
    let manifest = root.path().join(MANIFEST_PATH);
    std::fs::create_dir_all(manifest.parent().ok_or("manifest directory")?)?;
    std::fs::copy(shipped.join(MANIFEST_PATH), &manifest)?;
    let supplement = manifest.with_file_name(oteryn_client_assets::world::ITEM_SUPPLEMENT_MANIFEST);
    std::fs::copy(
        shipped
            .join(MANIFEST_PATH)
            .with_file_name(oteryn_client_assets::world::ITEM_SUPPLEMENT_MANIFEST),
        &supplement,
    )?;
    let inventory: serde_json::Value = serde_json::from_slice(&std::fs::read(&supplement)?)?;
    for row in inventory["files"].as_array().ok_or("missing item files")? {
        files.push(
            row["name"]
                .as_str()
                .ok_or("missing item file name")?
                .to_owned(),
        );
    }
    for file in &files {
        std::fs::copy(
            shipped.join("content/assets/files").join(file),
            pack.join(file),
        )?;
    }
    let mut map = town_window(&[], (0, 0, 7));
    let mut step = |dx: i32| {
        map.header.origin.x += dx;
        map.tiles = vec![MapTile {
            position: map.header.origin,
            items: vec![MapItem {
                definition: MapDefinition::Item(NonZeroU32::MIN),
                count: 1,
                sub_type: 0,
                origin: MapOrigin::DisplayOnly,
                appearance_id: 4526,
            }],
            more: false,
            ground_speed: 100,
        }];
        World::resolve_live_map(root.path(), &map)
    };
    step(0)?;
    std::fs::remove_dir_all(&pack)?;
    std::fs::remove_file(&manifest)?;
    std::fs::remove_file(supplement)?;
    let moved = step(1)?;
    assert_eq!(moved.tile_count(), 1);
    assert!(moved.atlas().cell_count() as usize > BUILTIN_CELLS);
    Ok(())
}

/// Every value the scene, the lights and the minimap read from two worlds.
fn assert_same_world(reused: &World, fresh: &World, step: &str) -> Result<(), BatchError> {
    use crate::scene::Scene;
    assert!(reused.atlas == fresh.atlas, "atlas pixels: {step}");
    assert_eq!(reused.center, fresh.center, "{step}");
    assert_eq!(reused.tiles, fresh.tiles, "{step}");
    assert_eq!(reused.layers, fresh.layers, "{step}");
    assert_eq!(reused.player, fresh.player, "{step}");
    assert_eq!(reused.item_lights, fresh.item_lights, "{step}");
    assert_eq!(reused.minimap_colors, fresh.minimap_colors, "{step}");
    assert_eq!(reused.covering_tiles, fresh.covering_tiles, "{step}");
    assert_eq!(reused.first_visible_floor, fresh.first_visible_floor);
    assert_eq!(
        format!("{:?}{:?}", reused.animations, reused.effects),
        format!("{:?}{:?}", fresh.animations, fresh.effects),
        "{step}"
    );
    let draw = |world: &World| {
        let own = oteryn_renderer::TileCoord::new(world.center.0, world.center.1);
        Scene::centered_on(
            std::sync::Arc::new(world.clone()),
            Some(oteryn_renderer::TileCoord::new(0, 0)),
            own,
            StepDir::South,
            &[],
        )
    };
    assert_eq!(
        draw(reused)?.sprites().instances(),
        draw(fresh)?.sprites().instances(),
        "{step}"
    );
    Ok(())
}

#[test]
fn reused_assets_draw_every_step_like_a_fresh_load() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let town = town(&root)?;
    let start = town_window(&town, (0, 0, 7));
    let mut cleared = start.clone();
    let removed = cleared.tiles.remove(cleared.tiles.len() / 2);
    let mut dropped = start.clone();
    let tile = dropped
        .tiles
        .iter_mut()
        .find(|tile| tile.position == start.header.origin)
        .ok_or("own tile")?;
    let gold = MapItem {
        appearance_id: 3031,
        count: 50,
        ..tile.items[0]
    };
    tile.items.push(gold);
    let mut overfull = start.clone();
    let tile = overfull.tiles.first_mut().ok_or("tile")?;
    tile.items = vec![gold; MAX_TILE_DRAWS + 1];
    let mut reused = LiveAssets::open(&root)?;
    let steps = [
        ("start", start.clone()),
        ("east", town_window(&town, (1, 0, 7))),
        ("back", start.clone()),
        ("tile cleared", cleared),
        ("tile back", start.clone()),
        ("item appears", dropped),
        ("up", town_window(&town, (0, 0, 6))),
        ("down", town_window(&town, (0, 0, 8))),
        ("far", town_window(&town, (8, -6, 7))),
    ];
    assert!(!removed.items.is_empty());
    for (name, map) in &steps {
        let world = World::resolve_with(&mut reused, map, None)?;
        let fresh = World::resolve_with(&mut LiveAssets::open(&root)?, map, None)?;
        assert!(world.tile_count() > 0, "{name}");
        assert_same_world(&world, &fresh, name)?;
        // A refused window must not disturb the next one.
        assert!(World::resolve_with(&mut reused, &overfull, None).is_err());
    }
    Ok(())
}
