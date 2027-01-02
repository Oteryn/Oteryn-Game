//! Exact region geometry, bounded independently from character exploration POIs.
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use oteryn_protocol_oteryn::cyclopedia::region_atlas as atlas;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
use oteryn_world_bundle::subarea::Table;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::cyclopedia::atlas::region_page::page;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;
    #[test]
    fn atlas_pages_preserve_native_region_names_and_exact_sparse_coverage() {
        let table = Table {
            areas: vec![
                oteryn_world_bundle::subarea::Area {
                    id: 23,
                    key: String::new(),
                    name: "Hrodmir".into(),
                    parent: None,
                    source_record_sha256: String::new(),
                    town_id: None,
                    hometown: false,
                    temple: None,
                },
                oteryn_world_bundle::subarea::Area {
                    id: 109,
                    key: String::new(),
                    name: "Nibelor".into(),
                    parent: Some(23),
                    source_record_sha256: String::new(),
                    town_id: None,
                    hometown: false,
                    temple: None,
                },
            ],
            runs: (0..130)
                .map(|y| oteryn_world_bundle::subarea::Run {
                    floor: -7,
                    y,
                    begin: 20,
                    end: 24,
                    subarea: 109,
                })
                .collect(),
            ..Default::default()
        };
        let first = atlas::decode(&page(&table, 0).expect("first")).expect("wire");
        assert_eq!(first.next, Some(64));
        assert_eq!(first.runs.len(), 64);
        assert_eq!(first.areas[1].name, "Nibelor");
        assert_eq!(first.areas[1].parent, 23);
        let last = atlas::decode(&page(&table, 128).expect("last")).expect("wire");
        assert_eq!(last.runs[0].y, 128);
        assert_eq!(last.next, None);
        assert!(page(&table, 131).is_none());
    }
}
