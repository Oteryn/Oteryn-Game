//! W12: discovery membership and POI candidates come from admitted native subarea masks.

use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::content::{ActiveGeneration, CollisionClass, LogicalCell, NativeEntryMovementCells};
use crate::domain::cyclopedia::{BasicArea, Point};
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
use crate::map::boot::{BundleCollisionIndexExt, BundleMap};
use oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::DISCOVERY;
use oteryn_world_bundle::subarea::Table;
use std::collections::BTreeSet;

pub struct AdmittedArea {
    pub digest: [u8; 32],
    pub pool: Vec<Point>,
    pub area: u32,
    pub legacy_area: u32,
    pub main_areas: BTreeSet<u32>,
    pub subarea: Option<u32>,
    pub subareas: Vec<(u32, u32)>,
}

pub fn main_areas(table: &Table) -> BTreeSet<u32> {
    table
        .masks
        .iter()
        .filter(|mask| mask.admitted_tiles > 0)
        .filter_map(|mask| {
            let index = table
                .areas
                .binary_search_by_key(&mask.subarea, |area| area.id)
                .ok()?;
            table.areas[index].parent
        })
        .collect()
}

/// World-level admission is independent of whether the entry cell lies in a mask.
pub fn admit_world(
    active: Option<&ActiveGeneration>,
    cells: &NativeEntryMovementCells,
) -> Option<()> {
    let NativeMovementCollisionIndex::Bundle(index) = cells.index() else {
        return None;
    };
    let map = index.map();
    let table = &map.overlay.base().subareas;
    let sampling = rules(active)?;
    legacy_area(table, map.entry_start)?;
    table
        .masks
        .iter()
        .any(|mask| mask.admitted_tiles as usize >= sampling.generated_count)
        .then_some(())
}

pub fn legacy_area(table: &Table, entry: crate::map::overlay::TilePos) -> Option<u32> {
    if let Some((area, _)) = table.resolve(entry.x, entry.y, entry.floor) {
        return Some(area);
    }
    // The authored default hometown supplies the legacy regional pool when the
    // spawn tile is just outside the survey mask. It grants no position credit.
    let area = table.town(table.default_town?)?;
    let region = area.parent.unwrap_or(area.id);
    main_areas(table).contains(&region).then_some(region)
}

pub fn admit_at(
    owner: &ProgressionOwner<'_, '_, '_, '_, impl ProgressionHost>,
    start: Point,
) -> Option<AdmittedArea> {
    admit_source(
        owner.active_generation,
        owner.movement_cells(),
        owner.bundle_map()?,
        start,
    )
}

pub fn admit_source(
    active: Option<&ActiveGeneration>,
    cells: &NativeEntryMovementCells,
    map: &BundleMap,
    start: Point,
) -> Option<AdmittedArea> {
    let sampling = rules(active)?;
    let table = &map.overlay.base().subareas;
    let (area, subarea) = table.resolve(
        u16::try_from(start.x).ok()?,
        u16::try_from(start.y).ok()?,
        i8::try_from(start.floor).ok()?,
    )?;
    let legacy_area = legacy_area(table, map.entry_start)?;
    let walkable = |point| poi_walkable(cells, map, point);
    if !walkable(start) {
        return None;
    }
    let subareas: Vec<_> = table
        .areas
        .iter()
        .filter_map(|a| a.parent.map(|parent| (parent, a.id)))
        .collect();
    let mut pool = Vec::with_capacity(sampling.pool_limit);
    let mut visible = Vec::with_capacity(sampling.generated_count);
    // Crystal 201189f8 restricts Rookgaard POIs to z=7 and z=8. Bundle floors negate z.
    'candidates: for run in table.runs.iter().filter(|run| {
        run.subarea == subarea
            && (subarea != DISCOVERY.rookgaard || DISCOVERY.floors.contains(&run.floor))
    }) {
        for x in run.begin..run.end {
            let point = Point {
                x: i32::from(x),
                y: i32::from(run.y),
                floor: i16::from(run.floor),
            };
            if point.in_window(start) {
                // Small subareas still need to admit progress reads and finds.
                if visible.len() < sampling.generated_count && walkable(point) {
                    visible.push(point);
                }
            } else if walkable(point) {
                // Crystal discovery_system.lua:458–488 checks visibility before
                // counting candidates. Bound the hidden pool across the subarea.
                pool.push(point);
                if pool.len() == sampling.pool_limit {
                    break 'candidates;
                }
            }
        }
    }
    pool.extend(
        visible
            .into_iter()
            .take(sampling.generated_count.saturating_sub(pool.len())),
    );
    if pool.len() < sampling.generated_count {
        return None;
    }
    Some(AdmittedArea {
        digest: map.overlay.base().digest(),
        pool,
        area,
        legacy_area,
        main_areas: main_areas(table),
        subarea: Some(subarea),
        subareas,
    })
}

pub fn rules(active: Option<&ActiveGeneration>) -> Option<BasicArea> {
    let sampling = BasicArea::embedded()?;
    let native = active?.native_gameplay()?;
    let index = native.item_index()?;
    for key in [
        DISCOVERY.backpack,
        crate::domain::currency::Coin::Gold.production_key(),
        crate::domain::currency::Coin::Platinum.production_key(),
        crate::domain::currency::Coin::Crystal.production_key(),
    ] {
        index.revision(key)?;
    }
    Some(sampling)
}

pub fn poi_walkable(cells: &NativeEntryMovementCells, map: &BundleMap, point: Point) -> bool {
    let (Ok(x), Ok(y), Ok(floor)) = (
        u16::try_from(point.x),
        u16::try_from(point.y),
        i8::try_from(point.floor),
    ) else {
        return false;
    };
    if map
        .facts
        .doors()
        .at(crate::map::overlay::TilePos { x, y, floor })
    {
        return false;
    }
    cells.index().lookup(
        cells.scope(),
        LogicalCell {
            x: point.x,
            y: point.y,
            z: i32::from(-point.floor),
        },
    ) == Ok(CollisionClass::Walkable)
}
