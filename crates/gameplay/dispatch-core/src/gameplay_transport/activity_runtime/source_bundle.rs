//! Core part of `gameplay_transport::activity_runtime::source_bundle`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::ActiveGeneration;
use crate::content::NativeEntryStart;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::foundation::RuntimeScopeRefV1;
use oteryn_world_bundle::bundle;
use oteryn_world_bundle::sector;
use oteryn_world_bundle::writer;
use serde::Deserialize;
use sha2::Digest;
use sha2::Sha256;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Capture {
    pub source_entry: [i32; 3],
    source_bounds: [i32; 6],
    source_regions: Vec<[i32; 6]>,
    pub source_identity_bindings: Vec<Binding>,
    item_policies: Vec<Policy>,
    pub tiles: Vec<Tile>,
}

#[derive(Deserialize)]
pub struct Binding {
    pub external_id: String,
    pub target: Target,
}

#[derive(Deserialize)]
pub struct Target {
    pub family: String,
    pub key: String,
    pub revision: String,
}

#[derive(Deserialize)]
pub struct Policy {
    pub server_item_id: u32,
    source_top_order: u8,
    ground: bool,
    ground_speed: u16,
    block_solid: bool,
    pub block_projectile: bool,
    pickupable: bool,
    dynamic_kind: Option<String>,
}

#[derive(Deserialize)]
pub struct Tile {
    pub source_position: [i32; 3],
    otbm_flags: u32,
    house_id: Option<u32>,
    zones: Vec<u16>,
    pub items: Vec<Item>,
}

#[derive(Deserialize)]
pub struct Item {
    pub server_item_id: u32,
    pub depth: u8,
    pub attributes: BTreeMap<String, serde_json::Value>,
}

fn refusal(source: PinnedActivitySourceRoom, stage: &str, error: impl std::fmt::Debug) {
    #[cfg(any(test, feature = "test-support"))]
    eprintln!("Source Bundle {} {stage}: {error:?}", source.name());
    let _ = (source, stage, error);
}

pub fn qualify_for_scope(
    room: &QualifiedNativeEntryRoom,
    source: PinnedActivitySourceRoom,
    active: &ActiveGeneration,
    scope: RuntimeScopeRefV1,
) -> Result<QualifiedNativeEntryRoom, ()> {
    let world = scope.world_id();
    if room.movement_cells().scope().world_id != world
        || room.map_revision_digest() != <[u8; 32]>::from(Sha256::digest(source.bytes()))
        || room.compiled().server_digest() != active.identity().server_artifact_digest()
        || room.compiled().client_digest() != active.identity().client_artifact_digest()
        || room.source_world().is_none()
    {
        return Err(());
    }
    let capture: Capture = serde_json::from_slice(source.bytes()).map_err(|_| ())?;
    if capture.source_regions.is_empty()
        || capture.tiles.iter().any(|tile| {
            let [x, y, z] = tile.source_position;
            !capture.source_regions.iter().any(|&[a, b, c, d, e, f]| {
                (a..=c).contains(&x) && (b..=d).contains(&y) && (e..=f).contains(&z)
            })
        })
    {
        return Err(());
    }
    let native = active.native_gameplay().ok_or(())?;
    let index = native.item_index().ok_or(())?;
    let bindings: BTreeMap<_, _> = capture
        .source_identity_bindings
        .iter()
        .map(|binding| {
            Ok((
                binding.external_id.parse::<u32>().map_err(|_| ())?,
                &binding.target,
            ))
        })
        .collect::<Result<_, ()>>()?;
    let policies: BTreeMap<_, _> = capture
        .item_policies
        .iter()
        .map(|policy| (policy.server_item_id, policy))
        .collect();
    let mut palette = Vec::with_capacity(policies.len());
    let mut palette_ids = BTreeMap::new();
    for (id, policy) in &policies {
        if policy.source_top_order > 3 {
            return Err(());
        }
        let target = bindings.get(id).ok_or(())?;
        let static_surface = crate::content::qualified_static_binding(
            &target.family,
            &target.key,
            &target.revision,
            *id,
        );
        let definition_id = if static_surface {
            let facts = crate::content::qualified_static_surface(&target.key).ok_or(())?;
            if facts.block_solid != policy.block_solid
                || facts.blocks_projectile != policy.block_projectile
                || facts.ground
                    != policy
                        .ground
                        .then_some((!policy.block_solid, policy.ground_speed))
                || policy.pickupable
                || policy.dynamic_kind.is_some()
            {
                refusal(
                    source,
                    "static policy mismatch",
                    (
                        *id,
                        &target.key,
                        policy.block_solid,
                        policy.block_projectile,
                        policy.ground,
                        policy.ground_speed,
                        policy.pickupable,
                        &policy.dynamic_kind,
                    ),
                );
                return Err(());
            }
            crate::content::static_surface_definition_id(&target.key).ok_or(())?
        } else {
            if target.family != "Item" {
                refusal(
                    source,
                    "unsupported binding family",
                    (*id, &target.family, &target.key),
                );
                return Err(());
            }
            index
                .definition_ref("Item", &target.key, &target.revision)
                .ok_or_else(|| {
                    refusal(
                        source,
                        "native Item binding unavailable",
                        (*id, &target.key, &target.revision),
                    )
                })?
                .get()
                - 1
        };
        palette_ids.insert(*id, u32::try_from(palette.len()).map_err(|_| ())?);
        palette.push(bundle::PaletteEntry {
            key: target.key.clone(),
            family: if static_surface {
                bundle::Family::Terrain
            } else {
                bundle::Family::Item
            },
            id: definition_id,
            terrain: if policy.ground {
                Some(bundle::Terrain {
                    kind: bundle::TerrainKind::Ground,
                    walkable: Some(!policy.block_solid),
                    ground_speed: Some(policy.ground_speed),
                    blocks_projectile: Some(policy.block_projectile),
                })
            } else {
                static_surface.then_some(bundle::Terrain {
                    kind: bundle::TerrainKind::Common,
                    walkable: None,
                    ground_speed: None,
                    blocks_projectile: Some(policy.block_projectile),
                })
            },
        });
    }
    let source_world = room.source_world().ok_or(())?;
    let mut closed_items = std::collections::BTreeSet::new();
    for tile in &capture.tiles {
        let [x, y, z] = tile.source_position;
        if source_world
            .lookup(
                room.movement_cells().scope(),
                crate::content::LogicalCell { x, y, z },
            )
            .is_err()
        {
            closed_items.extend(tile.items.iter().map(|item| item.server_item_id));
        }
    }
    // Only actually UNKNOWN placements need a conservative Item wall view.
    // Unplaced callback states must keep one unambiguous qualified definition.
    // Static surfaces retain their exact canonical Ground/Common semantics;
    // the final per-cell proof below still refuses any open UNKNOWN cell.
    let mut closed_palette_ids = palette_ids.clone();
    for id in closed_items {
        let normal = palette_ids.get(&id).ok_or(())?;
        let mut closed = palette.get(*normal as usize).ok_or(())?.clone();
        if closed.family != bundle::Family::Item {
            continue;
        }
        closed.terrain = Some(bundle::Terrain {
            kind: bundle::TerrainKind::Wall,
            walkable: None,
            ground_speed: None,
            // This is a conservative seal for an unknown dynamic source item,
            // not the raw item's proven projectile policy.
            blocks_projectile: None,
        });
        closed_palette_ids.insert(id, u32::try_from(palette.len()).map_err(|_| ())?);
        palette.push(closed);
    }
    let mut sectors = BTreeMap::<(i8, u16, u16), writer::Sector>::new();
    let mut dropped_teleports = Vec::new();
    for tile in &capture.tiles {
        let [x, y, z] = tile.source_position;
        let (x, y, floor) = (
            u16::try_from(x).map_err(|_| ())?,
            u16::try_from(y).map_err(|_| ())?,
            i8::try_from(z.checked_neg().ok_or(())?).map_err(|_| ())?,
        );
        let qualified = source_world
            .lookup(
                room.movement_cells().scope(),
                crate::content::LogicalCell {
                    x: i32::from(x),
                    y: i32::from(y),
                    z,
                },
            )
            .is_ok();
        let tile_palette = if qualified {
            &palette_ids
        } else {
            &closed_palette_ids
        };
        let mut items = Vec::with_capacity(tile.items.len());
        let mut ordinal = 0u8;
        for item in &tile.items {
            if item
                .attributes
                .keys()
                .any(|key| key != "dest" && key != "22" && key != "15")
            {
                return Err(());
            }
            let mut attrs = sector::Attrs::default();
            if let Some(count) = item.attributes.get("15") {
                attrs.count = Some(u8::try_from(count.as_u64().ok_or(())?).map_err(|_| ())?);
            }
            // OTBM attribute22 is an explicitly present u16 charge count;
            // zero remains present, rather than becoming an absent attribute.
            if let Some(charges) = item.attributes.get("22") {
                attrs.charges = Some(u16::try_from(charges.as_u64().ok_or(())?).map_err(|_| ())?);
            }
            if let Some(destination) = item.attributes.get("dest") {
                let [dx, dy, dz]: [i32; 3] =
                    serde_json::from_value(destination.clone()).map_err(|_| ())?;
                if [dx, dy, dz] == [0; 3] {
                    dropped_teleports.push(
                        crate::map::view::placement_key(
                            crate::map::overlay::TilePos { x, y, floor },
                            ordinal,
                        )
                        .ok_or(())?,
                    );
                } else {
                    attrs.teleport = Some((
                        u16::try_from(dx).map_err(|_| ())?,
                        u16::try_from(dy).map_err(|_| ())?,
                        i8::try_from(dz.checked_neg().ok_or(())?)
                            .map_err(|_| ())?
                            .to_le_bytes()[0],
                    ));
                }
            }
            items.push(sector::Item {
                palette: *tile_palette.get(&item.server_item_id).ok_or(())?,
                depth: item.depth,
                attrs,
            });
            if item.depth == 0 {
                ordinal = ordinal.checked_add(1).ok_or(())?;
            }
        }
        sectors
            .entry((floor, y / 32, x / 32))
            .or_insert_with(|| writer::Sector {
                floor,
                sx: x / 32,
                sy: y / 32,
                tiles: Vec::new(),
            })
            .tiles
            .push(sector::Tile {
                x,
                y,
                flags: tile.otbm_flags,
                house: tile.house_id.unwrap_or(0),
                zones: tile.zones.clone(),
                items,
            });
    }
    let mut floors: Vec<_> = sectors.keys().map(|key| key.0).collect();
    let [mut min_x, mut min_y, mut max_x, mut max_y, _, _] = capture.source_bounds;
    // The codec requires every retained TP coordinate to fit its metadata
    // extent. Sparse extent is not source coverage: no destination tile,
    // terrain policy, placement grant or cross-scope return is created here.
    for destination in sectors
        .values()
        .flat_map(|sector| &sector.tiles)
        .flat_map(|tile| &tile.items)
        .filter_map(|item| item.attrs.teleport)
    {
        let (x, y, floor) = destination;
        min_x = min_x.min(i32::from(x));
        min_y = min_y.min(i32::from(y));
        max_x = max_x.max(i32::from(x));
        max_y = max_y.max(i32::from(y));
        floors.push(i8::from_ne_bytes([floor]));
    }
    floors.sort_unstable();
    floors.dedup();
    dropped_teleports.sort_unstable();
    let manifest = writer::Manifest {
        subareas: Default::default(),
        format: bundle::FORMAT.into(),
        min_reader_version: bundle::VERSION,
        projection_class: "server".into(),
        compiler_version: "oteryn-pinned-activity-source-v1".into(),
        build_class: bundle::BuildClass::Production,
        identity: writer::Identity {
            content_revision: active.identity().content_revision().into(),
            required_capabilities: if palette
                .iter()
                .any(|entry| crate::content::qualified_static_surface(&entry.key).is_some())
            {
                vec!["source-static-surfaces-v1".into()]
            } else {
                Vec::new()
            },
            provenance_summary: format!(
                "zimbadev/crystalserver@201189f871d23597b82caf88fd611454a2ddefb8:{}",
                source.name()
            ),
            ..Default::default()
        },
        world: writer::Extent {
            min_x: u16::try_from(min_x).map_err(|_| ())?,
            min_y: u16::try_from(min_y).map_err(|_| ())?,
            max_x: u16::try_from(max_x.checked_add(1).ok_or(())?).map_err(|_| ())?,
            max_y: u16::try_from(max_y.checked_add(1).ok_or(())?).map_err(|_| ())?,
            floors,
        },
        palette,
        draft_areas: Vec::new(),
        skipped_provisional_keys: Vec::new(),
        dropped_teleports,
        spawns: Default::default(),
        npcs: Default::default(),
    };
    let sectors: Vec<_> = sectors
        .into_values()
        .map(|mut sector| {
            sector.tiles.sort_by_key(|tile| (tile.y, tile.x));
            sector
        })
        .collect();
    let bytes = writer::write(&manifest, &sectors, &Default::default())
        .map_err(|error| refusal(source, "codec write", error))?;
    let decoded = bundle::read(&bytes).map_err(|error| refusal(source, "codec read", error))?;
    let pins = crate::map::BundlePins {
        digest: decoded.digest,
        project_format_version: manifest.identity.project_format_version.clone(),
        world_schema_version: manifest.identity.world_schema_version.clone(),
        content_revision: manifest.identity.content_revision.clone(),
        production: true,
    };
    let base =
        crate::map::load(&bytes, &pins).map_err(|error| refusal(source, "base load", error))?;
    let [x, y, z] = capture.source_entry;
    let checked = crate::map::boot::check(
        bytes.clone(),
        crate::map::boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: crate::map::overlay::TilePos {
                x: u16::try_from(x).map_err(|_| ())?,
                y: u16::try_from(y).map_err(|_| ())?,
                floor: i8::try_from(z.checked_neg().ok_or(())?).map_err(|_| ())?,
            },
        },
    )
    .map_err(|error| refusal(source, "map check", error))?;
    let map = checked.boot_for_scope(scope, |key| {
        let (id, target) = bindings.iter().find(|(_, target)| target.key == key)?;
        let policy = policies.get(id)?;
        let admitted = native.item_policy(&target.key, &target.revision).map(|policy| policy.record());
        let pickupable = policy.pickupable && admitted.is_some_and(|record| matches!(&record.semantics.physical,
            crate::content::ReferenceItemField::Known(physical) if physical.pickupable == crate::content::ReferenceItemField::Known(true)));
        let door = policy.dynamic_kind.as_deref() == Some("door") && admitted.is_some_and(|record| matches!(&record.semantics.classification,
            crate::content::ReferenceItemField::Known(classification) if classification.item_type == crate::content::ReferenceItemField::Known(crate::content::ReferenceItemType::Door)));
        Some(crate::map::facts::ItemDefinition { reference: index.definition_ref("Item", &target.key, &target.revision)?, solid: Some(policy.block_solid), blocks_projectile: policy.block_projectile, pickupable, door })
    }).map_err(|error|refusal(source,"map boot",error))?;
    let cells = map.movement_cells(room.movement_cells()).map_err(|_| ())?;
    #[cfg(any(test, feature = "test-support"))]
    for tile in &capture.tiles {
        let [x, y, z] = tile.source_position;
        let before = room.movement_cells().spell_tiles().lookup(
            room.movement_cells().scope(),
            crate::content::LogicalCell { x, y, z },
        );
        let at = crate::content::LogicalCell { x, y, z };
        let after = cells.spell_tiles().lookup(cells.scope(), at);
        let same = match (&before, &after) {
            (Ok(before), Ok(after)) => {
                before.flags() == after.flags()
                    && before.ground_source_id() == after.ground_source_id()
                    && before.ground_speed() == after.ground_speed()
                    && before.top_source_ids() == after.top_source_ids()
            }
            (Err(_), Ok(after)) => {
                cells.index().lookup(cells.scope(), at)
                    == Ok(crate::content::CollisionClass::Blocked)
                    && after.flags().block_projectile
            }
            (Err(_), Err(crate::content::SpellTileLookupError::Unknown)) => {
                cells.index().lookup(cells.scope(), at)
                    == Ok(crate::content::CollisionClass::Blocked)
            }
            _ => false,
        };
        if !same {
            eprintln!(
                "Source Bundle {} first sealed-cell mismatch {at:?} source={:?} bundle={:?}",
                source.name(),
                before.as_ref().map(|tile| (
                    tile.flags(),
                    tile.ground_source_id(),
                    tile.ground_speed(),
                    tile.top_source_ids().to_vec()
                )),
                after.as_ref().map(|tile| (
                    tile.flags(),
                    tile.ground_source_id(),
                    tile.ground_speed(),
                    tile.top_source_ids().to_vec()
                ))
            );
            break;
        }
    }
    let view = room
        .pinned_activity_bundle_view(
            cells,
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            NativeEntryStart {
                x,
                y,
                floor: i16::try_from(z).map_err(|_| ())?,
            },
            &bytes,
        )
        .ok_or_else(|| refusal(source, "sealed Source view", ()))?;
    for tile in &capture.tiles {
        let [x, y, z] = tile.source_position;
        let source_cell = crate::content::LogicalCell { x, y, z };
        let target_cell = crate::content::LogicalCell { x, y, z };
        match room
            .movement_cells()
            .spell_tiles()
            .lookup(room.movement_cells().scope(), source_cell)
        {
            Ok(expected) => {
                let actual = view
                    .movement_cells()
                    .spell_tiles()
                    .lookup(view.movement_cells().scope(), target_cell)
                    .map_err(|error| {
                        refusal(source, "qualified tile lookup", (target_cell, error))
                    })?;
                if actual.flags() != expected.flags() {
                    refusal(
                        source,
                        "qualified tile flags",
                        (target_cell, expected.flags(), actual.flags()),
                    );
                    return Err(());
                }
            }
            Err(_) => {
                if view
                    .movement_cells()
                    .index()
                    .lookup(view.movement_cells().scope(), target_cell)
                    == Ok(crate::content::CollisionClass::Walkable)
                {
                    refusal(source, "UNKNOWN tile became walkable", target_cell);
                    return Err(());
                }
                if view
                    .movement_cells()
                    .spell_tiles()
                    .lookup(view.movement_cells().scope(), target_cell)
                    .is_ok_and(|tile| !tile.flags().block_projectile)
                {
                    refusal(
                        source,
                        "UNKNOWN tile became projectile-transparent",
                        target_cell,
                    );
                    return Err(());
                }
            }
        }
    }
    Ok(view)
}
