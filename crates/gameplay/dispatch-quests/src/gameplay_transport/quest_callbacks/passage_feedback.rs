//! Player-relative magic selected from the visible passage before publication.
use crate::map::boot::BundleMap;
use crate::map::view::MapFacts;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Effects {
    present: u16,
    absent: u16,
}

pub(super) fn select(map: &BundleMap, key: &str, passages: &[u64]) -> Option<u16> {
    let [wall] = passages else { return None };
    static LINES: LazyLock<BTreeMap<String, Effects>> = LazyLock::new(|| {
        // Malformed embedded content is a build defect.
        #[allow(clippy::expect_used)]
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/feedback/passage-effects.json"
        ))
        .expect("invalid passage feedback")
    });
    let effects = LINES.get(key)?;
    Some(if map.facts.base_hidden(*wall) {
        effects.absent
    } else {
        effects.present
    })
}
