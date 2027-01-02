//! Q4/Q6 condition potions, composed with the existing item-use gate, physical actor
//! reservation, player condition owner, fenced burn and unresolved spell lane.
//! Crystal 201189f `potions.lua:1-31,52-54,63,78-80,125-129,141-147`.

use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseRequest;
use crate::durability::item_use::condition_potions::PreparedConditionPotion;
use crate::foundation::StagedSpellBatch;
use crate::gameplay_transport::actor_spell::owner_commit::PlayerBatchPreflight;

#[derive(Debug)]
pub struct PendingConditionPotion {
    pub fence: CurrentCharacterItemFence,
    pub request: ItemUseRequest,
    pub application: PreparedConditionPotion,
    pub physical: StagedSpellBatch,
    pub player: PlayerBatchPreflight,
}
