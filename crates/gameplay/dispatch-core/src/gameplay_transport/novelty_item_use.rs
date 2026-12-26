//! Core part of `gameplay_transport::novelty_item_use`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::consume_transform::ConsumeTransformRequest;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ExactActorRef;
use crate::foundation::MovementLocalPosition;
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
    if at.floor.abs_diff(10) >= 2 || at.x.abs_diff(32891) >= 2 || at.y.abs_diff(31619) >= 2 {
        "The lantern begins to glow as you polish it."
    } else if has_key {
        "The lantern reveals a hidden door. You have the key to open it."
    } else {
        "The lantern reveals a hidden door. You need its key to open it."
    }
}
