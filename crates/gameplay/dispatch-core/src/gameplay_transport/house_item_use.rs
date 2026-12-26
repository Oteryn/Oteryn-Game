//! Core part of `gameplay_transport::house_item_use`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::CommandRef;
use crate::foundation::ExactActorRef;
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_items::novelty_items::NoveltyEffects;

#[derive(Debug)]
pub struct PendingHouseClue {
    pub actor: ExactActorRef,
    pub command: CommandRef,
    pub fence: CurrentCharacterItemFence,
    pub intent: Vec<u8>,
    pub position: MovementLocalPosition,
    pub clue: &'static str,
    pub recovered: Option<NoveltyEffects>,
}
