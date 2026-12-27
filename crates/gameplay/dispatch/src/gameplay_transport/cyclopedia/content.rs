//! W12: discovery membership and POI candidates come from admitted native subarea masks.
use super::*;
#[cfg(test)]
use oteryn_world_bundle::subarea::Table;
use crate::map::boot::BundleCollisionIndexExt;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_progression::gameplay_transport::cyclopedia::content::admit_world;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::cyclopedia::content::legacy_area;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::cyclopedia::content::main_areas;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::overlay::TilePos;
    use oteryn_world_bundle::subarea::{Area, Mask, Run};

    #[test]
    fn measuring_tibia_entry_outside_a_mask_uses_authored_default_town_region() {
        let make_area = |id, parent, town_id: Option<u32>| Area {
            id,
            parent,
            town_id,
            hometown: town_id.is_some(),
            name: format!("Area {id}"),
            key: format!("oteryn:area.{id}"),
            source_record_sha256: "1".repeat(64),
            temple: None,
        };
        let table = Table {
            areas: vec![
                make_area(1, None, None),
                make_area(2, None, None),
                make_area(3, Some(1), Some(12)),
                make_area(4, Some(2), None),
            ],
            default_town: Some(12),
            masks: vec![3, 4].into_iter().map(|subarea| Mask {
                subarea,
                asset: String::new(),
                compressed_sha256: String::new(),
                bmp_sha256: String::new(),
                source_record_sha256: String::new(),
                source_tiles: 20,
                admitted_tiles: 20,
            }).collect(),
            runs: vec![Run { floor: -7, y: 10, begin: 10, end: 30, subarea: 4 }],
            ..Table::default()
        };
        let spawn = TilePos { x: 9, y: 10, floor: -7 };
        assert_eq!(table.resolve(spawn.x, spawn.y, spawn.floor), None);
        assert_eq!(legacy_area(&table, spawn), Some(1));
        assert_eq!(legacy_area(&table, TilePos { x: 10, ..spawn }), Some(2));
    }
}
