//! Core part of `gameplay_transport::quest_callbacks::daily_world_gates`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::map::boot::BundleMap;

pub const NIGHTMARE_EXITS: [(&str, u16, u16); 3] = [
    ("ankrahmun-north", 33255, 32678),
    ("darashia-north", 33215, 32273),
    ("darashia-west", 33032, 32400),
];

pub fn selected_exit<const N: usize>(
    layers: &[String],
    prefix: &str,
    exits: &[(&str, u16, u16); N],
) -> Option<(u16, u16)> {
    let mut selected = layers.iter().filter_map(|key| {
        let suffix = key.strip_prefix(prefix)?;
        exits
            .iter()
            .find(|(name, _, _)| *name == suffix)
            .map(|(_, x, y)| (*x, *y))
    });
    let one = selected.next()?;
    selected.next().is_none().then_some(one)
}

pub(super) fn nightmare_entry_active(map: &BundleMap, variant: &str) -> bool {
    let layers = map.overlay.base().active_layers();
    selected_exit(layers, "nightmare_isle/", &NIGHTMARE_EXITS).is_some()
        && layers
            .iter()
            .any(|layer| layer.strip_prefix("nightmare_isle/") == Some(variant))
}
