//! Core part of `gameplay_transport::novelty_item_use`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod pending;

use crate::durability::consume_transform::ConsumeTransformRequest;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ExactActorRef;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_gameplay_items::novelty_items::NoveltyEffects;

#[derive(Debug)]
pub struct PendingItemEffect {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterItemFence,
    pub request: ConsumeTransformRequest,
    pub effects: NoveltyEffects,
    pub lantern_clue: Option<&'static str>,
    pub cue_position: crate::foundation::MovementLocalPosition,
    pub before_revision: u64,
    pub after: Option<crate::spell::cast::PlayerSpellState>,
    pub death: Option<super::actor_spell::PlayerDeath>,
}

pub fn lantern_feedback(at: MovementLocalPosition, has_key: bool) -> &'static str {
    if at.floor.abs_diff(NOVELTY_SOURCES.floor) >= 2
        || at.x.abs_diff(NOVELTY_SOURCES.x) >= 2
        || at.y.abs_diff(NOVELTY_SOURCES.y) >= 2
    {
        NOVELTY_SOURCES.glow
    } else if has_key {
        NOVELTY_SOURCES.unlocked
    } else {
        NOVELTY_SOURCES.locked
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoveltySources<'a> {
    pub lantern: &'a str,
    pub range: (u16, u16),
    pub watches: [u16; 3],
    pub key: &'a str,
    pub glow: &'a str,
    pub unlocked: &'a str,
    pub locked: &'a str,
    pub x: i32,
    pub y: i32,
    pub floor: i16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static NOVELTY_SOURCES: std::sync::LazyLock<NoveltySources<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/items/watches-and-lantern.json"
        ))
        .expect("invalid watches-and-lantern content")
    });

#[test]
fn loads_novelty_sources() {
    assert!(NOVELTY_SOURCES.range.0 <= NOVELTY_SOURCES.range.1);
}
pub fn is_watch(key: &str) -> bool {
    key.strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse().ok())
        .is_some_and(is_watch_id)
}

pub fn is_watch_id(id: u16) -> bool {
    (NOVELTY_SOURCES.range.0..=NOVELTY_SOURCES.range.1).contains(&id)
        || NOVELTY_SOURCES.watches.contains(&id)
}

pub fn carries_lantern_key(inventory: &crate::durability::item_use::ItemUseInventory) -> bool {
    inventory
        .equipment
        .iter()
        .chain(
            inventory
                .backpack
                .iter()
                .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item)),
        )
        .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
        .any(|item| item.definition.production_key == NOVELTY_SOURCES.key)
}
