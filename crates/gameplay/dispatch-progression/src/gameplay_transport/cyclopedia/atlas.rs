//! Static atlas facts from the actual admitted bundle; exploration POIs stay on the legacy query.

pub mod region_page;

use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::guild_intent::GuildReply;
use oteryn_protocol_oteryn::cyclopedia::geometry as wire;
use oteryn_protocol_oteryn::cyclopedia::geometry::{
    Area, AreaPage, GeometryPage, Reply, Request, Run,
};
use std::collections::HashSet;

pub async fn dispatch(
    owner: &ProgressionOwner<'_, '_, '_, '_, impl ProgressionHost>,
    admitted: AdmittedSession,
    payload: &[u8],
) -> GuildReply {
    let Ok(request) = wire::decode_request(payload) else {
        return GuildReply::Rejected;
    };
    let runtime = owner.runtime.lock().await;
    if !oteryn_gameplay_dispatch_core::gameplay_transport::battle_instinct_status::actor_is_current(
        &runtime, admitted,
    ) || oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
        &runtime,
        owner.active_generation,
    )
    .is_none()
    {
        return GuildReply::Rejected;
    }
    drop(runtime);
    let Some(map) = owner.bundle_map() else {
        return GuildReply::Rejected;
    };
    project(&map.overlay.base().subareas, request)
        .and_then(|reply| wire::encode_reply(&reply).ok())
        .map_or(GuildReply::Rejected, GuildReply::Payload)
}

pub fn project(table: &oteryn_world_bundle::subarea::Table, request: Request) -> Option<Reply> {
    wire::encode_request(request).ok()?;
    if request.floor == wire::AREA_LIST {
        if request.area != 0
            && !table
                .areas
                .iter()
                .any(|area| area.id == request.area && area.parent.is_none())
        {
            return None;
        }
        let present: HashSet<_> = table.runs.iter().map(|run| run.subarea).collect();
        let parents: HashSet<_> = table
            .areas
            .iter()
            .filter(|area| present.contains(&area.id))
            .filter_map(|area| area.parent)
            .collect();
        let mut areas: Vec<_> = table
            .areas
            .iter()
            .filter(|area| {
                area.parent.unwrap_or(0) == request.area
                    && (present.contains(&area.id) || parents.contains(&area.id))
            })
            .collect();
        areas.sort_by_key(|area| area.id);
        let after = usize::from(request.after);
        if after > areas.len() {
            return None;
        }
        let more = areas.len() - after > wire::AREA_PAGE;
        let areas: Vec<_> = areas
            .into_iter()
            .skip(after)
            .take(wire::AREA_PAGE)
            .map(|area| Area {
                id: area.id,
                parent: area.parent.unwrap_or(0),
                name: area.name.clone(),
            })
            .collect();
        let next = if more {
            Some((after + areas.len()).try_into().ok()?)
        } else {
            None
        };
        return Some(Reply::Areas(AreaPage {
            parent: request.area,
            after: request.after,
            next,
            areas,
        }));
    }
    let selected = table.areas.iter().find(|area| area.id == request.area)?;
    let members: HashSet<_> = table
        .areas
        .iter()
        .filter(|area| {
            area.id == selected.id
                || (selected.parent.is_none() && area.parent == Some(selected.id))
        })
        .map(|area| area.id)
        .collect();
    let runs: Vec<_> = table
        .runs
        .iter()
        .filter(|run| -run.floor == request.floor && members.contains(&run.subarea))
        .collect();
    if runs.len() > wire::MAX_RUNS {
        return None;
    }
    let bounds = if runs.is_empty() {
        [0; 4]
    } else {
        [
            runs.iter().map(|r| r.begin).min()?,
            runs.iter().map(|r| r.y).min()?,
            runs.iter().map(|r| r.end).max()?.checked_sub(1)?,
            runs.iter().map(|r| r.y).max()?,
        ]
    };
    let offset = usize::from(request.after) * wire::RUN_PAGE;
    if offset > runs.len() {
        return None;
    }
    let next = if runs.len() - offset > wire::RUN_PAGE {
        Some(request.after.checked_add(1)?)
    } else {
        None
    };
    let total = runs.len().try_into().ok()?;
    let runs = runs
        .into_iter()
        .skip(offset)
        .take(wire::RUN_PAGE)
        .map(|r| Run {
            y: r.y,
            begin: r.begin,
            end: r.end,
            subarea: r.subarea,
        })
        .collect();
    Some(Reply::Geometry(GeometryPage {
        area: request.area,
        floor: request.floor,
        page: request.after,
        next,
        total,
        bounds,
        runs,
    }))
}

pub fn page(table: &oteryn_world_bundle::subarea::Table, after: u32) -> Option<Vec<u8>> {
    crate::gameplay_transport::cyclopedia::atlas::region_page::page(table, after)
}
