//! Actor-census-scoped hit jobs. One slot per authored objective; no allocation after damage.
use crate::foundation::ExactActorRef;

pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::quest_hits::queue::{
    DamageTarget, Snapshot,
};

/// A direct rune may credit its primary creature damage. Area/chain batches with
/// distinct damage targets require their own target-selection owner.
pub(crate) fn direct_damage_target(
    effects: &[crate::foundation::runtime_actor_spell_types::OwnerCombatEffect],
) -> Option<(ExactActorRef, u16)> {
    let mut damage = damage_effects(effects);
    let first = damage.next()?;
    damage
        .all(|effect| effect.target == first.target)
        .then_some((first.target, first.sub_ordinal))
}

pub(crate) fn damage_effects(
    effects: &[crate::foundation::runtime_actor_spell_types::OwnerCombatEffect],
) -> impl Iterator<Item = &crate::foundation::runtime_actor_spell_types::OwnerCombatEffect> {
    use crate::foundation::runtime_actor_spell_types::OwnerCombatChange;
    effects.iter().filter(|effect| {
        matches!(
            effect.change,
            OwnerCombatChange::Damage { .. } | OwnerCombatChange::DamageWithHealing { .. }
        )
    })
}
