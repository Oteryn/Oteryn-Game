//! The Herald's source attack runs on the private Instance AI clock.

use crate::content::bosses::activity_template::herald::HeraldRedFloors;
use oteryn_gameplay_dispatch_core::gameplay_transport::herald_fire_fields::Plate;

pub fn red_floors(map: &crate::map::boot::BundleMap) -> Option<[Plate; 3]> {
    use crate::map::overlay::TilePos;
    use crate::map::view;
    use crate::map::view::EntrySource;
    let plate = |(x, y)| {
        let tile =
            view::compose_tile(&map.overlay, &map.facts, TilePos { x, y, floor: -15 }).ok()??;
        tile.entries.into_iter().find_map(|entry| {
            let EntrySource::Base { placement_key, .. } = entry.source else {
                return None;
            };
            matches!(
                entry.facts.appearance_id,
                HeraldRedFloors::UNSTEPPED | HeraldRedFloors::STEPPED
            )
            .then_some((placement_key, entry.facts))
        })
    };
    let [first, second, third] = HeraldRedFloors::PLATES.map(plate);
    Some([first?, second?, third?])
}
