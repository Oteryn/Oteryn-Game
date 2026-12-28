//! Core part of `gameplay_transport::quest_callbacks::daily_world_gates`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::map::boot::BundleMap;

// Crystal 201189f fury_gates.lua:5–15; values are legacy z, as in movement's sealed proof.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DailyWorldGatesContent {
    #[serde(rename = "source")]
    _source: &'static str,
    pub fury_exits: [(&'static str, u16, u16); 10],
    pub nightmare_exits: [(&'static str, u16, u16); 3],
    pub ladders: [(u16, u16, u16, i16); 16],
    pub nightmare_entries: [u16; 3],
    pub nightmare_landing: (u16, u16, i16),
    pub fury_landing: (i32, i32, i16),
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static GATES: std::sync::LazyLock<DailyWorldGatesContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/movement/daily-world-gates.json"
    ))
    .expect("invalid daily world gates content")
});

#[test]
fn daily_world_gates_content_invariants() {
    assert_eq!(GATES.fury_exits.len(), 10);
    assert!(GATES.fury_exits.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(GATES.nightmare_exits.len(), 3);
    assert!(GATES.nightmare_exits.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(GATES.ladders.len(), 16);
    assert!(GATES.ladders.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(GATES.nightmare_entries.len(), 3);
    assert!(GATES.nightmare_entries.windows(2).all(|w| w[0] < w[1]));
}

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
    selected_exit(layers, "nightmare_isle/", &GATES.nightmare_exits).is_some()
        && layers
            .iter()
            .any(|layer| layer.strip_prefix("nightmare_isle/") == Some(variant))
}
