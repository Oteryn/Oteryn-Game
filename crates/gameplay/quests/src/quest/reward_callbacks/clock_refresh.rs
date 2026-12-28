//! One carried item spent for the current second in one track, however often. Crystal
//! actions_fragrance.lua:3-12 works also while an earlier fragrance still lasts. An item that
//! drives a creature out (actions_purified_soul.lua:2-13) has the same terms: each use claims
//! another living creature, so the stamp alone is what the player keeps.
use super::{RewardCallback, StateCondition, StateMutation};

pub(super) fn refreshes(c: &RewardCallback) -> bool {
    let ([stamp], [spent], Some(carried)) = (
        c.state_ops.as_slice(),
        c.take.as_slice(),
        c.carried_item.as_deref(),
    ) else {
        return false;
    };
    c.repeatable
        && !c.completes
        && spent.item == carried
        && spent.count == 1
        && spent.fluid_subtype.is_none()
        && stamp.valid()
        && stamp.from == StateCondition::Any
        && stamp.effect == StateMutation::SetNow
        && c.storage.is_empty()
        && c.present.is_empty()
        && c.inventory.is_empty()
        && c.participants.is_empty()
        && c.weighted_rewards.is_empty()
        && c.weighted_exchange.is_none()
        && c.give.is_none()
        && c.fee.is_none()
        && c.experience.is_none()
        && c.outfit.is_none()
        && c.outfits.is_empty()
        && c.mount.is_none()
        && c.achievement.is_none()
        && c.achievement_progress.is_empty()
        && c.counter.is_none()
        && c.map_mark.is_none()
        && c.survey.is_none()
        && c.world_claim.is_none()
        && c.world_contribution.is_none()
        && c.temporary_creature.is_none()
        && !c.per_occurrence_mint
        && !c.carried_exchange
        && c.carried_target.is_none()
        && (c.creature_target.is_none() || c.capture_creature)
        && c.self_target.is_none()
        && c.corpse_target.is_none()
        && c.peer_requires.is_none()
}
