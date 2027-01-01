//! Player-facing names of outfits, mounts and controls.
use super::*;

pub use oteryn_client_ui::appearance::{appearance_name, caption};

// Aliases can represent different allowed addons. Number collisions in catalogue order,
// before filtering, so the preview and list keep the same names after a search.
pub fn outfit_labels(panel: &Panel) -> std::collections::BTreeMap<&str, String> {
    let mut groups = std::collections::BTreeMap::<String, Vec<&str>>::new();
    for key in outfits(panel) {
        groups.entry(appearance_name(key)).or_default().push(key);
    }
    let mut labels = std::collections::BTreeMap::new();
    for (name, keys) in groups {
        for (index, key) in keys.iter().enumerate() {
            labels.insert(
                *key,
                if keys.len() > 1 {
                    format!("{} ({})", name, index + 1)
                } else {
                    name.clone()
                },
            );
        }
    }
    labels
}
