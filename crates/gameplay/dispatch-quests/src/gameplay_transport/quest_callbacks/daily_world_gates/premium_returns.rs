//! Crystal assigns these ground actions at startup. The native tiles carry no AID.
use super::Gate;
use crate::map::{
    boot::BundleMap,
    overlay::TilePos,
    view::{MapFacts, placement_key},
};
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Passage {
    #[serde(rename = "source")]
    _source: &'static str,
    ground: u16,
    entries: Vec<(u16, u16, i8)>,
    destination: (u16, u16, i8),
    effect: u16,
}

#[allow(clippy::expect_used)] // Invalid embedded movement content is a build defect.
static PASSAGES: LazyLock<Vec<Passage>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/movement/premium-returns.json"
    ))
    .expect("invalid movement/premium-returns content")
});

pub(super) fn gate(map: &BundleMap, pos: TilePos, ground: u32) -> Option<Gate> {
    let cell = (pos.x, pos.y, pos.floor.checked_neg()?);
    let mut matches = PASSAGES.iter().filter(|rule| rule.entries.contains(&cell));
    let rule = matches.next()?;
    if matches.next().is_some()
        || map.facts.base_hidden(placement_key(pos, 0)?)
        || map.facts.base_entry(pos, 0, ground)?.appearance_id != rule.ground
    {
        return None;
    }
    let (x, y, z) = rule.destination;
    Some(Gate::PremiumReturn(
        TilePos {
            x,
            y,
            floor: z.checked_neg()?,
        },
        rule.effect,
    ))
}

#[test]
fn premium_returns_are_unambiguous_and_land_off_the_gate() {
    let mut entries = std::collections::BTreeSet::new();
    for rule in PASSAGES.iter() {
        assert!(!rule.entries.is_empty());
        assert!(rule.entries.iter().all(|&cell| entries.insert(cell)));
    }
    assert!(
        PASSAGES
            .iter()
            .all(|rule| !entries.contains(&rule.destination))
    );
}
