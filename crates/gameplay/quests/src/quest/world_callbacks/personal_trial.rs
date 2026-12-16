//! A bounded retryable personal trial, admitted by a captured native STEP receipt.
use super::{ActorKind, Callback, Trigger};

/// Personal trial entry may schedule monsters without turning a shared lever.
/// It cannot deliver value or combine another map operation with that entry.
pub fn admitted(callback: &Callback) -> bool {
    (callback.trigger == Trigger::StepIn || damselfly_lure(callback))
        && callback.actor_kind == ActorKind::Player
        && callback.requires_world_admission
        && callback.has_personal_state()
        && callback.lever.is_none()
        && !callback.reversible
        && callback
            .effects
            .encounter
            .as_ref()
            .is_some_and(|e| e.timing.is_some_and(|timing| timing.eject_to.is_none()))
        && !callback.effects.completes_quest
        && callback.effects.quest_completion.is_none()
        && callback.effects.portals.is_none()
        && callback.effects.item_cycle.is_none()
        && callback.effects.transform.is_none()
        && callback.effects.item_reward.is_none()
        && callback.effects.outfit_reward.is_none()
        && callback.effects.mount_reward.is_none()
        && callback.passages.is_empty()
        && callback.teleport.is_none()
}

/// The basin consumes one real bait and schedules native capture subjects.
pub fn damselfly_lure(callback: &Callback) -> bool {
    use super::Position;
    let basin = Position {
        x: 33703,
        y: 32804,
        floor: -5,
    };
    callback.key == "oteryn:quest-callback/authored-within-the-tides/lovers-damselfly-lure"
        && callback.quest == "oteryn:quest.within_the_tides_quest"
        && callback.trigger == Trigger::Use
        && callback.selector.position == Some(basin)
        && callback.selector.native.as_ref().is_some_and(|native| {
            native.position == basin && native.ordinal == 1 && native.appearance == 38239
        })
        && callback.item_on_target.as_ref().is_some_and(|tool| {
            tool.item == "oteryn:item.tibia.i39339"
                && tool.selected_instance
                && tool.count == 1
                && !tool.reusable
                && tool.replacement.is_none()
                && tool.target_replacement.is_none()
                && !tool.target_remove
                && tool.ingredients.is_empty()
                && tool.alternatives.is_empty()
        })
        && callback
            .effects
            .encounter
            .as_ref()
            .is_some_and(|encounter| {
                encounter.players.is_empty()
                    && encounter.phase.is_none()
                    && encounter.monsters.len() == 3
                    && encounter
                        .monsters
                        .iter()
                        .all(|monster| monster.creature == "oteryn:creature.emerald_damselfly")
            })
}

/// A position-bound, single-player room uses its own durable transaction clock.
pub(super) fn solo_room(callback: &Callback) -> bool {
    let Some(encounter) = &callback.effects.encounter else {
        return false;
    };
    let [member] = encounter.players.as_slice() else {
        return false;
    };
    callback.trigger == Trigger::StepIn
        && callback.actor_kind == ActorKind::Player
        && callback.requires_world_admission
        && callback.has_repeating_clock()
        && callback.lever.is_none()
        && !callback.opening_only
        && !callback.reversible
        && callback.selector.position == Some(member.from)
        && callback.selector.position_aliases.is_empty()
        && encounter
            .timing
            .is_some_and(|timing| timing.eject_to.is_some())
}
