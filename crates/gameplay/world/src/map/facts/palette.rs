// Embed only shards with matches. The full-catalogue tests detect new shards.
#[allow(clippy::expect_used)] // Malformed embedded world records are a build defect.
fn collision_ids(shards: &[&str], matches: fn(&serde_json::Value) -> bool) -> Vec<u16> {
    let mut ids = Vec::new();
    for shard in shards {
        let data: serde_json::Value = serde_json::from_str(shard).expect("world catalogue");
        for row in data["records"].as_array().expect("world records") {
            if matches(row) {
                let key = row["identity"]["key"].as_str().expect("identity key");
                ids.push(
                    key.rsplit_once(".i")
                        .expect("appearance key")
                        .1
                        .parse()
                        .expect("appearance id"),
                );
            }
        }
    }
    ids.sort_unstable();
    ids
}

/// The catalogue `floor_change` WorldObjects whose collision fact is `blocks_movement = true`
/// (ascending Tibia appearance ids; kept equal to the JSON by a test). Every other floor-change
/// record is walkable or has no collision fact (Terrain).
static SOLID_FLOOR_CHANGE: std::sync::LazyLock<Vec<u16>> = std::sync::LazyLock::new(|| {
    collision_ids(
        &[
            include_str!("../../../../../../content/world/objects/objects-05000-05499.json"),
            include_str!("../../../../../../content/world/objects/objects-08000-08499.json"),
            include_str!("../../../../../../content/world/objects/objects-09000-09499.json"),
        ],
        |r| {
            r["floor_change"]["state"] == "KNOWN"
                && r["collision"]["blocks_movement"]["state"] == "KNOWN"
                && r["collision"]["blocks_movement"]["value"] == true
        },
    )
});

/// Parses the large embedded content of this module before the node serves.
pub fn preload_content() {
    std::sync::LazyLock::force(&SOLID_FLOOR_CHANGE);
    std::sync::LazyLock::force(&UNWALKABLE_BORDERS);
    crate::map::facts::creature_race::preload_content();
}

// The Faceless Bane return anchor has this walkable floor decoration over its ground
// and no native Item solidity profile. Tibia Fandom archive: /wiki/Ornate_Carpet.
// The WorldObject catalogue marks the Cursed Crystal stair decoration as non-solid.
// Its floor changes are action callbacks, so the ordinary floor mask has no entry.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TilesData {
    faceless_bane_return_carpet: String,
    cursed_crystal_stair: String,
    ladder: String,
    bar_wall: [u16; 2],
    bar_ground: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static TILES: std::sync::LazyLock<TilesData> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/movement/palette-exceptions.json"
    ))
    .expect("invalid movement/palette-exceptions")
});

#[test]
fn tiles_content_loads() {
    assert!(TILES.bar_wall.is_sorted() && !TILES.ladder.is_empty());
}

// Non-solid Kazordoon WorldObjects represented by Item keys in the map.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Archways<'a> {
    #[serde(rename = "source")]
    _source: &'a str,
    kazordoon_archway: [&'a str; 2],
}

// A malformed embedded catalogue is a build defect.
#[allow(clippy::expect_used)]
static ARCHWAYS: std::sync::LazyLock<Archways<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/movement/archways.json"
    ))
    .expect("invalid embedded archways catalogue")
});

/// Whether the catalogue says the entry `key` names changes floors and can be walked onto: the
/// compiler routes stairs and holes to Item entries that production definitions leave without a
/// solidity fact, and a solid floor-change object (`SOLID_FLOOR_CHANGE`) is not one of them.
fn walkable_floor_change(key: &str) -> bool {
    palette_appearance(key).is_some_and(|id| {
        palette_mask(Family::Item, key) != 0 && SOLID_FLOOR_CHANGE.binary_search(&id).is_err()
    })
}

/// The `border` Terrain records whose catalogue `walkable` fact is not KNOWN true (ascending
/// Tibia appearance ids; kept equal to `content/world/terrain` by a test): shorelines, cliffs and
/// other borders that must keep blocking when the bundle states no solidity for them.
static UNWALKABLE_BORDERS: std::sync::LazyLock<Vec<u16>> = std::sync::LazyLock::new(|| {
    collision_ids(
        &[
            include_str!("../../../../../../content/world/terrain/terrain-00000-00499.json"),
            include_str!("../../../../../../content/world/terrain/terrain-01000-01499.json"),
            include_str!("../../../../../../content/world/terrain/terrain-01500-01999.json"),
            include_str!("../../../../../../content/world/terrain/terrain-02000-02499.json"),
            include_str!("../../../../../../content/world/terrain/terrain-03000-03499.json"),
            include_str!("../../../../../../content/world/terrain/terrain-04000-04499.json"),
            include_str!("../../../../../../content/world/terrain/terrain-05000-05499.json"),
            include_str!("../../../../../../content/world/terrain/terrain-05500-05999.json"),
            include_str!("../../../../../../content/world/terrain/terrain-06000-06499.json"),
            include_str!("../../../../../../content/world/terrain/terrain-06500-06999.json"),
            include_str!("../../../../../../content/world/terrain/terrain-07000-07499.json"),
            include_str!("../../../../../../content/world/terrain/terrain-07500-07999.json"),
            include_str!("../../../../../../content/world/terrain/terrain-08000-08499.json"),
        ],
        |r| {
            r["kind"]["value"] == "border"
                && !(r["walkable"]["state"] == "KNOWN" && r["walkable"]["value"] == true)
        },
    )
});

/// Whether the Item's routed Terrain facts allow passage when Item solidity is absent.
/// The base tile's ground already decides whether it can be walked on. A border
/// needs a walkable catalogue entry, and a wall needs an explicit walkable fact.
fn terrain_allows_item_passage(entry: &PaletteEntry) -> bool {
    let Some(terrain) = entry.terrain.as_ref() else {
        return false;
    };
    match terrain.kind {
        TerrainKind::Ground => true,
        TerrainKind::Border => {
            terrain.walkable != Some(false)
                && palette_appearance(&entry.key)
                    .is_some_and(|id| UNWALKABLE_BORDERS.binary_search(&id).is_err())
        }
        TerrainKind::Wall => terrain.walkable == Some(true),
        _ => false,
    }
}

/// Some wooden-bar tiles were compiled before their routed Terrain records
/// carried a projectile flag. Use the pinned Crystal collision for those appearances.
pub(super) fn wooden_bar_tile_projectile(entry: &PaletteEntry) -> Option<bool> {
    let terrain = entry.terrain?;
    let appearance = entry
        .key
        .strip_prefix("oteryn:item.tibia.i")
        .or_else(|| entry.key.strip_prefix("oteryn:terrain.tibia.i"))?
        .parse::<u16>()
        .ok()?;
    let [first, last] = TILES.bar_wall;
    if !(terrain.kind == TerrainKind::Wall && (first..=last).contains(&appearance)
        || terrain.kind == TerrainKind::Ground && appearance == TILES.bar_ground)
    {
        return None;
    }
    oteryn_world_bundle::crystal_item_collision::for_key(&format!(
        "oteryn:item.tibia.i{appearance}"
    ))
    .map(|collision| collision.blocks_projectile)
}

fn palette_facts(
    entry: &PaletteEntry,
    item: &impl Fn(&str) -> Option<ItemDefinition>,
) -> Result<PaletteFacts, FactsRefusal> {
    let reference = entry
        .id
        .checked_add(1)
        .and_then(NonZeroU32::new)
        .ok_or(FactsRefusal::ItemReference)?;
    let mut facts = EntryFacts {
        definition: MapDefinition::Terrain(reference),
        terrain_kind: entry.terrain.as_ref().map(|terrain| terrain.kind),
        appearance_id: view::appearance_id(
            &entry.key,
            palette_appearance(&entry.key).map(u32::from),
        ),
        blocks_projectile: entry.terrain.is_some_and(|terrain| {
            terrain
                .blocks_projectile
                .or_else(|| wooden_bar_tile_projectile(entry))
                .unwrap_or(terrain.kind == TerrainKind::Wall)
        }),
        pickupable: false,
        bound: false,
        count: 1,
        sub_type: 0,
    };
    // Crystal 201189f src/items/items.cpp:233 applies unpass to every layer,
    // including Soulpit's non-wall static decorations and blocked ground.
    let wall_blocks = entry
        .terrain
        .is_some_and(|terrain| terrain.kind == TerrainKind::Wall && terrain.walkable != Some(true));
    let mut solid = entry
        .terrain
        .as_ref()
        .is_some_and(|terrain| terrain.walkable == Some(false));
    let appearance = u32::from(facts.appearance_id);
    let closed = super::door_registry::closed_of(appearance).unwrap_or(appearance);
    let mut door = PaletteDoor::No;
    let static_surface = crate::content::qualified_static_surface(&entry.key);
    if let Some(surface) = static_surface {
        let terrain = match surface.ground {
            Some((walkable, speed)) => oteryn_world_bundle::bundle::Terrain {
                kind: TerrainKind::Ground,
                walkable: Some(walkable),
                ground_speed: Some(speed),
                blocks_projectile: Some(surface.blocks_projectile),
            },
            None => oteryn_world_bundle::bundle::Terrain {
                kind: TerrainKind::Common,
                walkable: None,
                ground_speed: None,
                blocks_projectile: Some(surface.blocks_projectile),
            },
        };
        if entry.family != Family::Terrain
            || entry.terrain != Some(terrain)
            || crate::content::static_surface_definition_id(&entry.key) != Some(entry.id)
        {
            return Err(FactsRefusal::ItemReference);
        }
        solid = surface.block_solid;
        facts.blocks_projectile = surface.blocks_projectile;
    }
    if entry.family == Family::Item {
        let definition = item(&entry.key)
            .filter(|definition| definition.reference == reference)
            .ok_or(FactsRefusal::ItemReference)?;
        facts.definition = MapDefinition::Item(reference);
        facts.blocks_projectile = entry
            .terrain
            .and_then(|terrain| terrain.blocks_projectile)
            .or_else(|| wooden_bar_tile_projectile(entry))
            .unwrap_or(
                definition.blocks_projectile
                    || entry
                        .terrain
                        .is_some_and(|terrain| terrain.kind == TerrainKind::Wall),
            );
        facts.pickupable = definition.pickupable;
        // The WorldObject record for Crystal's ladder 1968 states blocks_movement=false.
        // It is a use ladder and has no native Item solidity profile to carry that fact.
        solid = definition
            .solid
            .or_else(|| (entry.key == TILES.ladder).then_some(false))
            .unwrap_or_else(|| {
                entry.key != TILES.cursed_crystal_stair
                    && !ARCHWAYS.kazordoon_archway.contains(&entry.key.as_str())
                    && entry.key != TILES.faceless_bane_return_carpet
                    && !walkable_floor_change(&entry.key)
                    && !terrain_allows_item_passage(entry)
                    && !WALKABLE_TRAVERSAL_FIXTURES.contains(&facts.appearance_id)
            });
        door = palette_door(&entry.key, appearance, closed, item);
    }
    let level = super::door_registry::level_door_of(closed);
    let quest = super::door_registry::quest_door_of(closed);
    let ground_speed = entry
        .terrain
        .filter(|terrain| terrain.kind == TerrainKind::Ground)
        .and_then(|terrain| terrain.ground_speed)
        .or_else(|| super::item_ground_speed(entry));
    Ok(PaletteFacts {
        ground_speed,
        static_surface: static_surface.is_some(),
        family: entry.family,
        id: entry.id,
        facts,
        solid: solid || wall_blocks,
        door,
        door_predicates: DoorPredicates {
            level: level.is_some(),
            quest: quest.is_some(),
            authored_open: level.or(quest) == Some(appearance),
        },
    })
}

/// Whether the Item palette key `key` is a qualified closed/locked door, and the facts of its
/// open counterpart, which `item` must serve. The content profile decides doorhood
/// (`item_type` Door); the Game-owned registry only pairs a door with its open item.
fn palette_door(
    key: &str,
    authored: u32,
    closed: u32,
    item: &impl Fn(&str) -> Option<ItemDefinition>,
) -> PaletteDoor {
    if !item(key).is_some_and(|definition| definition.door) {
        return PaletteDoor::No;
    }
    let Some(closed_key) = door::open_key(key, authored, closed) else {
        return PaletteDoor::Sealed;
    };
    let key = closed_key.as_str();
    let key_door = super::door_registry::key_door_of(closed);
    let Some(open) = key_door
        .map(|(open, _)| open)
        .or_else(|| super::door_registry::level_door_of(closed))
        .or_else(|| super::door_registry::quest_door_of(closed))
        .or_else(|| door::open_of(closed))
    else {
        return PaletteDoor::Sealed;
    };
    let Some(open_key) = door::open_key(key, closed, open) else {
        return PaletteDoor::Sealed;
    };
    let (closed_solid, closed_projectile) = super::door_registry::closed_collision(closed);
    if item(key).is_none_or(|definition| {
        definition.solid.unwrap_or(true) != closed_solid
            || definition.blocks_projectile != closed_projectile
    }) {
        return PaletteDoor::Sealed;
    };
    let Some(definition) = item(&open_key) else {
        return PaletteDoor::Sealed;
    };
    // Qualified facts only: an item the profile does not describe reads `solid: None` and
    // blocks projectiles, and must not pass as a walkable open doorway.
    if definition.solid != Some(false) || definition.blocks_projectile {
        return PaletteDoor::Sealed;
    }
    let face = |appearance, default_solid| {
        let key = door::open_key(key, closed, appearance)?;
        let definition = item(&key)?;
        let (solid, projectile) = super::door_registry::closed_collision(appearance);
        if definition.solid.or(default_solid) != Some(solid)
            || definition.blocks_projectile != projectile
        {
            return None;
        }
        Some(EntryFacts {
            definition: MapDefinition::Item(definition.reference),
            appearance_id: u16::try_from(appearance).ok()?,
            blocks_projectile: projectile,
            terrain_kind: None,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        })
    };
    let key_forms = super::door_registry::key_closed_forms(closed)
        .and_then(|(unlocked, locked)| Some([face(unlocked, None)?, face(locked, None)?]));
    let starts_open = authored != closed;
    // A shared ordinary pose loses the original variant once opened. Preserve
    // the placed appearance at revision zero and resolve the donor's first pair on close.
    let closes_to = if key_door.is_none() && door::open_of(closed) == Some(open) {
        super::door_registry::plain_closed_of(open).unwrap_or(closed)
    } else {
        closed
    };
    let close_pose = if closes_to != authored {
        let Some(pose) = face(closes_to, (closes_to == closed).then_some(true)) else {
            return PaletteDoor::Sealed;
        };
        Some(pose)
    } else {
        None
    };
    PaletteDoor::Pair {
        close_pose,
        starts_open,
        closed_solid,
        key_door: key_door.is_some(),
        key_forms,
        locked: key_door.is_some_and(|(_, locked)| locked),
        open: EntryFacts {
            definition: MapDefinition::Item(definition.reference),
            terrain_kind: None,
            appearance_id: view::appearance_id(
                &open_key,
                palette_appearance(&open_key).map(u32::from),
            ),
            blocks_projectile: definition.blocks_projectile,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        },
        open_solid: false,
    }
}

#[cfg(test)]
#[test]
fn palette_catalogue_invariants() {
    assert_eq!(SOLID_FLOOR_CHANGE.len(), 5);
    assert!(SOLID_FLOOR_CHANGE.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(UNWALKABLE_BORDERS.len(), 244);
    assert!(UNWALKABLE_BORDERS.windows(2).all(|w| w[0] < w[1]));
    assert!(ARCHWAYS.kazordoon_archway[0] < ARCHWAYS.kazordoon_archway[1]);
}
