//! Test-only parameterization of the existing bundle/boot fixture, shared by movement lanes.
use super::*;

pub fn world() -> BundleWorld {
    world_with_protection_zones(&[])
}

pub fn world_with_protection_zones(protected_tiles: &[(u16, u16)]) -> BundleWorld {
    rectangle_with_protection_zones((0, 0), (127, 127), -7, protected_tiles)
}

/// The same real bundle fixture at donor coordinates. Every authored test tile
/// has ground and no house/PZ/collision; production geometry is never replaced.
pub fn rectangle(from: (u16, u16), to: (u16, u16), native_floor: i8) -> BundleWorld {
    rectangle_with_protection_zones(from, to, native_floor, &[])
}

fn rectangle_with_protection_zones(
    from: (u16, u16),
    to: (u16, u16),
    native_floor: i8,
    protected_tiles: &[(u16, u16)],
) -> BundleWorld {
    use oteryn_world_bundle::sector::{Attrs, Item, Tile};
    use oteryn_world_bundle::writer::Sector;
    let mut sectors = std::collections::BTreeMap::new();
    for y in from.1..=to.1 {
        for x in from.0..=to.0 {
            sectors
                .entry((y / 32, x / 32))
                .or_insert_with(Vec::new)
                .push(Tile {
                    x,
                    y,
                    flags: if protected_tiles.contains(&(x, y)) {
                        PROTECTION_ZONE
                    } else {
                        0
                    },
                    house: 0,
                    zones: vec![],
                    items: vec![Item {
                        palette: 0,
                        depth: 0,
                        attrs: Attrs::default(),
                    }],
                });
        }
    }
    let sectors = sectors
        .into_iter()
        .map(|((sy, sx), tiles)| Sector {
            floor: native_floor,
            sx,
            sy,
            tiles,
        })
        .collect();
    let extent = oteryn_world_bundle::writer::Extent {
        min_x: from.0,
        min_y: from.1,
        max_x: to.0.saturating_add(1),
        max_y: to.1.saturating_add(1),
        floors: vec![native_floor],
    };
    // Start next to the first authored corner (x 1, y 0 for `world`), so a rectangle
    // authored at donor coordinates still boots on one of its own tiles.
    let start = TilePos {
        x: from.0.saturating_add(1).min(to.0),
        y: from.1,
        floor: native_floor,
    };
    super::world_from_bundle_at(
        super::bundle_with_extent(Some(sectors), Some(extent)),
        start,
    )
}

pub fn cells(world_id: WorldId) -> NativeEntryMovementCells {
    let entry =
        crate::content::qualify_native_entry_room(world_id).expect("existing entry qualification");
    world()
        .movement_cells(entry.movement_cells())
        .expect("existing bundle movement adapter")
}
