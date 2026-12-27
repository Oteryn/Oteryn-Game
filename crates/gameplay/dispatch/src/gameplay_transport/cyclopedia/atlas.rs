//! Static atlas facts from the actual admitted bundle; exploration POIs stay on the legacy query.
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::cyclopedia::atlas::page;
#[cfg(test)]
use oteryn_gameplay_dispatch_progression::gameplay_transport::cyclopedia::atlas::project;
#[cfg(test)]
use oteryn_protocol_oteryn::cyclopedia::geometry as wire;
#[cfg(test)]
use oteryn_protocol_oteryn::cyclopedia::geometry::{Reply, Request};
#[cfg(test)]
pub(super) async fn dispatch(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payload: &[u8],
) -> GuildReply {
    oteryn_gameplay_dispatch_progression::gameplay_transport::cyclopedia::atlas::dispatch(
        &owner.progression(),
        admitted,
        payload,
    )
    .await
}
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    #[test]
    fn atlas_projects_bundle_regions_subareas_floors_and_complete_geometry_pages()
    -> Result<(), Box<dyn std::error::Error>> {
        use oteryn_world_bundle::subarea::{Area as NativeArea, Run as NativeRun, Table};
        let area = |id, parent, name: &str| NativeArea {
            id,
            parent,
            name: name.into(),
            key: format!("oteryn:area.{id}"),
            source_record_sha256: "1".repeat(64),
            town_id: None,
            hometown: false,
            temple: None,
        };
        let mut table = Table {
            areas: vec![
                area(1, None, "Harbor"),
                area(2, Some(1), "Inner harbor"),
                area(3, None, "Highlands"),
            ],
            ..Table::default()
        };
        table.runs = (0..1025)
            .map(|y| NativeRun {
                floor: -7,
                y,
                begin: 10,
                end: 20,
                subarea: 2,
            })
            .collect();
        table.runs.push(NativeRun {
            floor: -6,
            y: 2000,
            begin: 40,
            end: 50,
            subarea: 3,
        });
        let Reply::Areas(roots) = project(
            &table,
            Request {
                area: 0,
                floor: wire::AREA_LIST,
                after: 0,
            },
        )
        .ok_or("regions")?
        else {
            return Err("wrong region reply".into());
        };
        assert_eq!(roots.areas.iter().map(|a| a.id).collect::<Vec<_>>(), [1, 3]);
        let Reply::Areas(children) = project(
            &table,
            Request {
                area: 1,
                floor: wire::AREA_LIST,
                after: 0,
            },
        )
        .ok_or("subareas")?
        else {
            return Err("wrong subarea reply".into());
        };
        assert_eq!(children.areas[0].id, 2);
        let Reply::Geometry(first) = project(
            &table,
            Request {
                area: 1,
                floor: 7,
                after: 0,
            },
        )
        .ok_or("map")?
        else {
            return Err("wrong geometry reply".into());
        };
        assert_eq!(
            (first.runs.len(), first.total, first.next),
            (1024, 1025, Some(1))
        );
        assert_eq!(first.bounds, [10, 0, 19, 1024]);
        let Reply::Geometry(last) = project(
            &table,
            Request {
                area: 1,
                floor: 7,
                after: 1,
            },
        )
        .ok_or("continuation")?
        else {
            return Err("wrong continuation".into());
        };
        assert_eq!((last.runs.len(), last.next), (1, None));
        let Reply::Geometry(empty) = project(
            &table,
            Request {
                area: 1,
                floor: 6,
                after: 0,
            },
        )
        .ok_or("floor")?
        else {
            return Err("wrong floor reply".into());
        };
        assert_eq!(empty.total, 0);
        assert_eq!(wire::MAX_RUNS, oteryn_world_bundle::subarea::MAX_RUNS);
        assert_eq!(wire::MAX_AREAS, oteryn_world_bundle::subarea::MAX_AREAS);
        Ok(())
    }
}

#[path = "region_page.rs"]
mod region_page;
