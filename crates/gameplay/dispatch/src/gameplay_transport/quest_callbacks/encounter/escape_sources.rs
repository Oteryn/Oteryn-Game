//! Dynamic objects exposed when the eastern Citadel chamber collapses.
use crate::gameplay_transport::quest_callbacks::tile;
use crate::map::boot::BundleMap;
use oteryn_gameplay_quests::quest::shards_laboratory;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position, Trigger};

struct Source {
    key: &'static str,
    position: Position,
    appearance: u16,
}
fn sources() -> [Source; 3] {
    [
        Source {
            key: ESCAPE_ITEMS.magnolia_torch,
            position: Position {
                x: ESCAPE_ITEMS.torch.0,
                y: ESCAPE_ITEMS.torch.1,
                floor: ESCAPE_ITEMS.torch.2,
            },
            appearance: ESCAPE_ITEMS.torch_id,
        },
        Source {
            key: ESCAPE_ITEMS.magnolia_icicles,
            position: Position {
                x: ESCAPE_ITEMS.icicles.0,
                y: ESCAPE_ITEMS.icicles.1,
                floor: ESCAPE_ITEMS.icicles.2,
            },
            appearance: ESCAPE_ITEMS.icicles_id,
        },
        Source {
            key: shards_laboratory::MAGNOLIA_ROPE,
            position: shards_laboratory::MAGNOLIA_SHAFT,
            appearance: shards_laboratory::MAGNOLIA_SHAFT_APPEARANCE,
        },
    ]
}

pub(in crate::gameplay_transport) fn matches_source(
    callback: &Callback,
    position: Position,
    appearance: u16,
) -> bool {
    callback.trigger == Trigger::Use
        && callback.quest == shards_laboratory::QUEST
        && sources().iter().any(|source| {
            source.key == callback.key
                && source.position == position
                && source.appearance == appearance
        })
}

pub(super) fn sync(map: &BundleMap, visible: bool) {
    for source in &sources() {
        map.facts
            .project_light_period_item(tile(source.position), source.appearance, visible, 0);
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EscapeItems<'a> {
    magnolia_torch: &'a str,
    magnolia_icicles: &'a str,
    torch: (u16, u16, i8),
    icicles: (u16, u16, i8),
    torch_id: u16,
    icicles_id: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static ESCAPE_ITEMS: std::sync::LazyLock<EscapeItems<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/quests/magnolia-escape.json"
    ))
    .expect("invalid magnolia-escape content")
});

#[test]
fn loads_escape_items() {
    assert!(ESCAPE_ITEMS.torch != ESCAPE_ITEMS.icicles);
}
