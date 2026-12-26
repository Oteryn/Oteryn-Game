//! Part of `gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::preparation::targets`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::spell::SpellDefinition;

/// Whether the cast asks the PvP rule about the players it hits. Direct damage and the
/// single-target paralyze rune share the real PvP legality owner.
pub fn judges_players(
    spell: &SpellDefinition,
    profile: &crate::spell::executable_catalog::OperationalProfile,
) -> bool {
    spell.aggressive
        && spell.chain.is_none()
        && profile.dependencies.effects.iter().all(|e| {
            e.operation == "damage"
                || (matches!(
                    spell.carrier,
                    crate::spell::Carrier::Rune { item: 3165, .. }
                ) && e.operation == "condition"
                    && e.condition.as_ref().is_some_and(|c| c.kind == "paralyze"))
        })
        && profile
            .dependencies
            .abilities
            .iter()
            .all(|a| a.chain.is_none())
}
