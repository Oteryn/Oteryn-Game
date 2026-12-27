//! Core part of `gameplay_transport::cyclopedia`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::domain::cyclopedia::BasicArea;
use crate::domain::cyclopedia::Point;
use crate::durability::character_cyclopedia::DiscoveryRoster;
pub use crate::gameplay_transport::charm_progression::DISCOVERY;
use sha2::Digest;

pub struct PinnedDiscoveryRoster {
    pub digest: [u8; 32],
    pub subareas: DiscoveryRoster,
}

pub fn discovery_roster(map: &crate::map::boot::BundleMap) -> DiscoveryRoster {
    static PINNED: std::sync::Mutex<Option<PinnedDiscoveryRoster>> = std::sync::Mutex::new(None);
    let base = map.overlay.base();
    let digest = base.digest();
    let mut pinned = PINNED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(roster) = pinned.as_ref().filter(|roster| roster.digest == digest) {
        return roster.subareas.clone();
    }
    let subareas: DiscoveryRoster = BasicArea::embedded()
        .map_or_else(Vec::new, |sampling| {
            discoverable_subareas(&base.subareas, &sampling, |pos| map.facts.doors().at(pos))
        })
        .into();
    *pinned = Some(PinnedDiscoveryRoster {
        digest,
        subareas: subareas.clone(),
    });
    subareas
}

pub fn discoverable_subareas(
    table: &oteryn_world_bundle::subarea::Table,
    sampling: &BasicArea,
    excluded: impl Fn(crate::map::overlay::TilePos) -> bool,
) -> Vec<(u32, u32)> {
    let excluded = &excluded;
    let mut runs = std::collections::BTreeMap::<u32, Vec<_>>::new();
    for run in &table.runs {
        runs.entry(run.subarea).or_default().push(run);
    }
    table
        .areas
        .iter()
        .filter_map(|area| {
            let main = area
                .parent
                .filter(|id| DISCOVERY.mains.binary_search(id).is_ok())?;
            // Native runs are admitted walkable membership. Follow the discovery sampler's
            // run order, cap and door exclusion, and require an entry tile that can roll POIs.
            let cells = || {
                runs.get(&area.id).into_iter().flatten().flat_map(|run| {
                    (run.begin..run.end).filter_map(move |x| {
                        let pos = crate::map::overlay::TilePos {
                            x,
                            y: run.y,
                            floor: run.floor,
                        };
                        (!excluded(pos)).then_some(Point {
                            x: i32::from(pos.x),
                            y: i32::from(pos.y),
                            floor: i16::from(pos.floor),
                        })
                    })
                })
            };
            let pool: Vec<_> = cells().take(sampling.pool_limit).collect();
            (pool.len() >= sampling.generated_count
                && cells().any(|at| {
                    pool.iter()
                        .filter(|point| !point.in_window(at))
                        .take(sampling.generated_count)
                        .count()
                        == sampling.generated_count
                }))
            .then_some((main, area.id))
        })
        .collect()
}
