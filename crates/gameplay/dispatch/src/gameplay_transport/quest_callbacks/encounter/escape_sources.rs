//! Dynamic objects exposed when the eastern Citadel chamber collapses.
use crate::gameplay_transport::quest_callbacks::tile;
use crate::map::boot::BundleMap;

use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::escape_sources::sources;

pub(super) fn sync(map: &BundleMap, visible: bool) {
    for source in &sources() {
        map.facts
            .project_light_period_item(tile(source.position), source.appearance, visible, 0);
    }
}
