//! Exact region geometry, bounded independently from character exploration POIs.

use oteryn_protocol_oteryn::cyclopedia::region_atlas as atlas;
use oteryn_protocol_oteryn::cyclopedia::region_atlas::{Area, Page, RUNS_PER_PAGE, Run};
use oteryn_world_bundle::subarea::Table;

pub fn page(table: &Table, after: u32) -> Option<Vec<u8>> {
    let start = usize::try_from(after).ok()?;
    if start > table.runs.len() {
        return None;
    }
    let end = start.saturating_add(RUNS_PER_PAGE).min(table.runs.len());
    let runs: Vec<_> = table.runs[start..end]
        .iter()
        .map(|r| Run {
            area: r.subarea,
            x: r.begin,
            end: r.end,
            y: r.y,
            floor: -r.floor,
        })
        .collect();
    let mut ids = std::collections::BTreeSet::new();
    for run in &runs {
        let a = table.areas.iter().find(|a| a.id == run.area)?;
        ids.insert(a.id);
        ids.insert(a.parent?);
    }
    let areas = table
        .areas
        .iter()
        .filter(|a| ids.contains(&a.id))
        .map(|a| Area {
            id: a.id,
            parent: a.parent.unwrap_or(0),
            name: a.name.clone(),
        })
        .collect();
    atlas::encode(&Page {
        next: (end < table.runs.len()).then_some(u32::try_from(end).ok()?),
        areas,
        runs,
    })
    .ok()
}
