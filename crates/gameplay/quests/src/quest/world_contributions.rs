//! Exact inputs for contribution callbacks published by the quest content owner.
use super::{QuestTransition, reward_callbacks::RewardCallback, world_callbacks};

pub const AWASH: &str = "oteryn:quest.awash_world_change";
pub const STEAMSHIP: &str = "oteryn:quest.steamship_world_change";

const NORTH: &str = "oteryn:quest-callback/authored-awash-pump-north";
const MIDDLE: &str = "oteryn:quest-callback/authored-awash-pump-middle";
const SOUTH: &str = "oteryn:quest-callback/authored-awash-pump-south";

const COAL: &str = "oteryn:item.tibia.i12600";

pub fn ship_coal(callback: &RewardCallback) -> Option<u32> {
    let [coal] = callback.take.as_slice() else {
        return None;
    };
    (callback.quest == STEAMSHIP
        && callback.key == "oteryn:quest-reward/authored/steamship/donation"
        && callback.repeatable
        && callback.npc == "oteryn:npc.junkar_thais"
        && callback.carried_item.is_none()
        && callback.world_claim.is_none()
        && callback.give.is_none()
        && callback.fee.is_none()
        && callback.experience.is_none()
        && callback.storage.is_empty()
        && callback.state_ops.is_empty()
        && !callback.completes
        && coal.item == COAL
        && coal.fluid_subtype.is_none()
        && coal.count == 1)
        .then_some(u32::from(coal.count))
}

pub fn pump_coal(callback: &world_callbacks::Callback) -> Option<u32> {
    let input = callback.item_on_target.as_ref()?;
    let selector = callback.selector.native.as_ref()?;
    let position = selector.position;
    // Crystal 201189f8 data-global/world/world.otbm and data/items/items.xml.
    let pump = (
        callback.key.as_str(),
        position.x,
        position.y,
        position.floor,
        selector.appearance,
    );
    (callback.quest == AWASH
        && callback.requires_world_admission
        && callback.trigger == world_callbacks::Trigger::Use
        && callback.actor_kind == world_callbacks::ActorKind::Player
        && matches!(
            pump,
            (NORTH, 32558, 32007, -9, 12666)
                | (MIDDLE, 32560, 32014, -9, 12667)
                | (SOUTH, 32567, 32024, -9, 12666)
        )
        && selector.ordinal == 1
        && callback.selector.position.is_none()
        && callback.selector.unique.is_none()
        && callback.selector.action.is_none()
        && callback.passages.is_empty()
        && input.item == COAL
        && input.selected_instance
        && !input.on_step
        && !input.reusable
        && !input.target_remove
        && input.target_replacement.is_none()
        && input.ingredients.is_empty()
        && input.replacement.is_none()
        && input.alternatives.is_empty()
        && input.count == 1)
        .then_some(1)
}

pub(super) fn awash_transition(transition: &QuestTransition) -> bool {
    transition.quest == AWASH
        && matches!(transition.key.as_str(), NORTH | MIDDLE | SOUTH)
        && transition.experience.is_none()
}

pub(super) fn is_stateless_contribution(stage: &super::authored_bindings::Stage) -> bool {
    use super::authored_bindings::Trigger;
    !stage.completes
        && match &stage.trigger {
            Trigger::NpcDialogue {
                callback,
                alternatives,
            } => alternatives.is_empty() && ship_coal(callback).is_some(),
            Trigger::MapUse { callback } => pump_coal(callback).is_some(),
            _ => false,
        }
}
