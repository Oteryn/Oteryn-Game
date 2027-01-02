//! Optional, palette-resolved epoch layers (EVENTS-WORLD-1 W4).
use crate::{
    Error,
    bundle::{Manifest, PaletteEntry, Sector},
    sector,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub key: String,
    pub palette: Vec<PaletteEntry>,
    pub sectors: Vec<Sector>,
}

pub const MAX_LAYERS: usize = 32;

pub fn validate(manifest: &Manifest, layers: &[Layer]) -> Result<(), Error> {
    if layers.len() > MAX_LAYERS || !layers.windows(2).all(|p| p[0].key < p[1].key) {
        return Err(Error::Format("layer count/order".into()));
    }
    for layer in layers {
        if layer.key.is_empty()
            || layer.sectors.len() > 64
            || layer.sectors.is_empty()
            || !layer
                .sectors
                .windows(2)
                .all(|p| crate::bundle::order(&p[0]) < crate::bundle::order(&p[1]))
        {
            return Err(Error::Format("layer key/sector bounds/order".into()));
        }
        let mut local = manifest.clone();
        local.palette.clone_from(&layer.palette);
        crate::bundle::validate_manifest(&local)?;
        let mut budget = sector::Budget {
            tiles: 4096,
            entries: 65536,
        };
        for s in &layer.sectors {
            if s.tiles.iter().any(|tile| tile.house != 0) {
                return Err(Error::Family("layer touches a house".into()));
            }
            crate::bundle::validate_sector(&local, s)?;
            let raw = sector::encode(&s.tiles)?;
            let decoded =
                sector::decode(&raw, (s.sx, s.sy), crate::bundle::TILE_LIMITS, &mut budget)?;
            if decoded != s.tiles {
                return Err(Error::Format("layer sector coordinates".into()));
            }
        }
    }
    Ok(())
}

/// Hands every sector of a bundle to its visitor in table order.
pub type SectorVisitor<'a> = dyn FnMut(&Manifest, Sector) -> Result<(), Error> + 'a;

/// The replacing tiles of one sector by `(y, x)`.
type SectorTiles = BTreeMap<(u16, u16), sector::Tile>;

/// The layers one epoch selects, laid over the base bundle one sector at a time: the World
/// has millions of tiles, so the decoded base is never kept.
#[derive(Clone, Debug)]
pub struct Selection {
    /// The base manifest with the palettes of the selected layers appended.
    manifest: Manifest,
    /// The replacing tiles by sector.
    sectors: BTreeMap<(i8, u16, u16), SectorTiles>,
}

impl Selection {
    /// Select only layers admitted by this bundle; the caller supplies the epoch selection.
    /// No layer precedence is invented: overlapping selections are refused.
    pub fn new(mut manifest: Manifest, layers: &[Layer], selected: &[&str]) -> Result<Self, Error> {
        let mut sectors: BTreeMap<_, SectorTiles> = BTreeMap::new();
        for key in selected {
            let layer = layers
                .iter()
                .find(|layer| layer.key == *key)
                .ok_or_else(|| Error::Key(format!("layer not compiled: {key}")))?;
            let offset = u32::try_from(manifest.palette.len())
                .map_err(|_| Error::Limit("layer palette".into()))?;
            manifest.palette.extend_from_slice(&layer.palette);
            for sector in &layer.sectors {
                let tiles = sectors.entry(crate::bundle::order(sector)).or_default();
                for tile in &sector.tiles {
                    let mut tile = tile.clone();
                    for item in &mut tile.items {
                        item.palette = item
                            .palette
                            .checked_add(offset)
                            .ok_or_else(|| Error::Limit("layer palette".into()))?;
                    }
                    if tiles.insert((tile.y, tile.x), tile).is_some() {
                        return Err(Error::Family("selected layers overlap".into()));
                    }
                }
            }
        }
        Ok(Self { manifest, sectors })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Runs `base` and hands `visitor` its sectors with the selected tiles laid over them,
    /// still in table order.
    pub fn stream<T>(
        &self,
        base: impl FnOnce(&mut SectorVisitor<'_>) -> Result<T, Error>,
        visitor: &mut SectorVisitor<'_>,
    ) -> Result<T, Error> {
        let (mut tiles, mut entries) = (0usize, 0usize);
        let mut emit = |sector: Sector| {
            tiles += sector.tiles.len();
            entries += sector
                .tiles
                .iter()
                .map(|tile| tile.items.len())
                .sum::<usize>();
            if tiles > crate::bundle::BUNDLE_BUDGET.tiles
                || entries > crate::bundle::BUNDLE_BUDGET.entries
            {
                return Err(Error::Limit("composed layer totals".into()));
            }
            visitor(&self.manifest, sector)
        };
        let own = |(floor, sy, sx): (i8, u16, u16), tiles: &SectorTiles| Sector {
            floor,
            sy,
            sx,
            tiles: tiles.values().cloned().collect(),
        };
        let mut pending = self.sectors.iter().peekable();
        let read = base(&mut |_, mut sector| {
            let at = crate::bundle::order(&sector);
            while let Some((before, tiles)) = pending.next_if(|(next, _)| **next < at) {
                emit(own(*before, tiles))?;
            }
            if let Some((_, tiles)) = pending.next_if(|(next, _)| **next == at) {
                for (cell, tile) in tiles {
                    match sector
                        .tiles
                        .binary_search_by_key(cell, |base| (base.y, base.x))
                    {
                        Ok(index) if sector.tiles[index].house != 0 => {
                            return Err(Error::Family("layer intersects base house".into()));
                        }
                        Ok(index) => sector.tiles[index] = tile.clone(),
                        Err(index) => sector.tiles.insert(index, tile.clone()),
                    }
                }
            }
            emit(sector)
        })?;
        for (after, tiles) in pending {
            emit(own(*after, tiles))?;
        }
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::{BuildClass, Extent, FORMAT, Family, Identity, Manifest, VERSION};
    fn manifest() -> Manifest {
        Manifest {
            subareas: Default::default(),
            format: FORMAT.into(),
            min_reader_version: VERSION,
            projection_class: "server".into(),
            compiler_version: "test".into(),
            build_class: BuildClass::Production,
            identity: Identity::default(),
            world: Extent {
                min_x: 0,
                min_y: 0,
                max_x: 1,
                max_y: 1,
                floors: vec![-7],
            },
            palette: vec![],
            draft_areas: vec![],
            skipped_provisional_keys: vec![],
            dropped_teleports: vec![],
            spawns: Default::default(),
            npcs: Default::default(),
        }
    }

    #[test]
    fn a_refused_selection_composes_nothing() -> Result<(), Error> {
        let manifest = manifest();

        let tile = sector::Tile {
            x: 0,
            y: 0,
            flags: 0,
            house: 1,
            zones: vec![],
            items: vec![],
        };
        let sector = Sector {
            floor: 0,
            sx: 0,
            sy: 0,
            tiles: vec![tile],
        };
        let palette = vec![PaletteEntry {
            key: "item/test".into(),
            family: Family::Item,
            id: 0,
            terrain: None,
        }];
        let mut layer_sector = sector.clone();
        layer_sector.tiles[0].house = 0;
        let layer = Layer {
            key: "event".into(),
            palette,
            sectors: vec![layer_sector],
        };
        let base = |visitor: &mut SectorVisitor<'_>| visitor(&manifest, sector.clone());
        let layers = [layer];
        // The base tile belongs to a House.
        let event = Selection::new(manifest.clone(), &layers, &["event"])?;
        assert!(event.stream(base, &mut |_, _| Ok(())).is_err());
        for selection in [vec!["event", "missing"], vec!["event", "event"]] {
            assert!(Selection::new(manifest.clone(), &layers, &selection).is_err());
        }
        Ok(())
    }

    #[test]
    fn selected_tiles_are_laid_over_the_base_in_table_order() -> Result<(), Error> {
        let tile = |x, y, palette: &[u32]| sector::Tile {
            x,
            y,
            flags: 0,
            house: 0,
            zones: vec![],
            items: palette
                .iter()
                .map(|palette| sector::Item {
                    palette: *palette,
                    depth: 0,
                    attrs: Default::default(),
                })
                .collect(),
        };
        let sector = |floor, sx, tiles| Sector {
            floor,
            sx,
            sy: 0,
            tiles,
        };
        let entry = |id| PaletteEntry {
            key: format!("item/{id}"),
            family: Family::Item,
            id,
            terrain: None,
        };
        let layer = |key: &str, sectors| Layer {
            key: key.into(),
            palette: vec![entry(7)],
            sectors,
        };
        let layers = [
            layer(
                "a",
                vec![
                    sector(-7, 0, vec![tile(2, 0, &[0])]),
                    sector(-6, 1, vec![tile(32, 0, &[0])]),
                ],
            ),
            layer("b", vec![sector(-7, 1, vec![tile(33, 0, &[0])])]),
        ];
        let mut manifest = manifest();
        manifest.palette = vec![entry(1)];
        let selection = Selection::new(manifest, &layers, &["a", "b"])?;
        assert_eq!(selection.manifest().palette.len(), 3);
        let mut seen = Vec::new();
        selection.stream(
            |visitor| {
                let base = Manifest {
                    palette: vec![entry(1)],
                    ..selection.manifest().clone()
                };
                visitor(
                    &base,
                    sector(
                        -7,
                        0,
                        vec![tile(1, 0, &[0]), tile(2, 0, &[0, 0]), tile(3, 0, &[0])],
                    ),
                )?;
                visitor(&base, sector(-6, 0, vec![tile(0, 0, &[0])]))
            },
            &mut |manifest, sector| {
                assert_eq!(manifest.palette.len(), 3);
                seen.push(sector);
                Ok(())
            },
        )?;
        assert_eq!(
            seen,
            [
                sector(
                    -7,
                    0,
                    vec![tile(1, 0, &[0]), tile(2, 0, &[1]), tile(3, 0, &[0])],
                ),
                sector(-7, 1, vec![tile(33, 0, &[2])]),
                sector(-6, 0, vec![tile(0, 0, &[0])]),
                sector(-6, 1, vec![tile(32, 0, &[1])]),
            ]
        );
        Ok(())
    }
}
