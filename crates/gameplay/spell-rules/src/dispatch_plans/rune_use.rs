//! Pure carrier eligibility for the gated legacy USE qualification.
use super::ordinary_combat::has_world_geometry;
use oteryn_gameplay_content::content::spell_data::target::AllowedTargets;
use oteryn_gameplay_content::content::spell_data::{
    Carrier, Execution, SpellDefinition, SpellEffect,
};

/// The CrystalServer 3152 script limits ordinary healing to the caster.
pub fn target_rule(spell: &SpellDefinition) -> AllowedTargets {
    match spell.carrier {
        Carrier::Rune { item: 3152, .. } => AllowedTargets::SelfOnly,
        _ => spell.allowed_targets,
    }
}

/// Admit a player reference for ordinary damage runes. The combat owner checks PvP legality.
pub fn selects_player_for_damage(spell: &SpellDefinition) -> bool {
    spell.aggressive
        && spell.needs_target
        && matches!(spell.carrier, Carrier::Rune { .. })
        && !has_world_geometry(spell)
        && matches!(&spell.execution, Execution::Effects(effects)
            if !effects.is_empty()
                && effects.iter().all(|effect| matches!(effect, SpellEffect::Damage { .. })))
}

/// Rune families implemented by the admitted USE adapter. Geometry, source Item
/// policy, World policy and payment remain qualified by the existing cast owner.
pub fn direct_rune(spell: &SpellDefinition) -> bool {
    match (&spell.carrier, &spell.execution) {
        (
            Carrier::Rune {
                item: 3177 | 3203, ..
            },
            Execution::NativeProfile(profile),
        ) => {
            let behavior = &profile.spell()["execution"]["native_behavior"];
            behavior["key"] == "acquire_summon"
                && matches!(
                    (&spell.carrier, behavior["parameters"]["source"].as_str()),
                    (Carrier::Rune { item: 3177, .. }, Some("target_creature"))
                        | (Carrier::Rune { item: 3203, .. }, Some("corpse_tile"))
                )
        }
        (Carrier::Rune { item: 3152, .. }, Execution::Effects(effects)) => {
            !spell.aggressive
                && spell.needs_target
                // Accept the existing authored shape, then apply the narrower cast rule.
                && matches!(
                    spell.allowed_targets,
                    AllowedTargets::SelfOnly | AllowedTargets::SelfOrOwnSummons
                )
                && !has_world_geometry(spell)
                && matches!(
                    effects.as_slice(),
                    [SpellEffect::Heal { .. }, SpellEffect::RemoveCondition { condition }]
                        if condition == "paralyze"
                )
        }
        (Carrier::Rune { item: 3165, .. }, Execution::Effects(effects)) => {
            !has_world_geometry(spell)
                && effects.len() == 1
                && effects.iter().all(|effect| {
                    matches!(effect, SpellEffect::ResolvedOther { profile, .. }
                        if profile.operation == "condition"
                            && profile.condition.as_ref().is_some_and(|c| c.kind == "paralyze"))
                })
        }
        (
            Carrier::Rune {
                item: 3174 | 3179 | 17512,
                ..
            },
            Execution::Effects(effects),
        ) => {
            !has_world_geometry(spell)
                && !effects.is_empty()
                && effects.iter().all(|effect| {
                    matches!(
                        effect,
                        SpellEffect::Damage { .. } | SpellEffect::Heal { .. }
                    )
                })
        }
        (
            Carrier::Rune {
                item: 3149 | 3164 | 3166 | 3172 | 3173 | 3176 | 3188 | 3190 | 3192,
                ..
            },
            Execution::Effects(effects),
        ) => {
            effects.iter().any(|effect| {
                matches!(effect,
                SpellEffect::ResolvedOther { profile, .. }
                    if profile.operation == "create_item" && profile.created_item.is_some())
            }) && effects.iter().all(|effect| {
                matches!(effect,
                    SpellEffect::ResolvedOther { profile, .. }
                        if (profile.operation == "create_item" && profile.created_item.is_some())
                            || profile.operation == "presentation_only")
            })
        }
        (
            Carrier::Rune {
                item: 3156 | 3180, ..
            },
            Execution::NativeProfile(profile),
        ) => profile.dependencies()["effects"]
            .as_array()
            .is_some_and(|effects| {
                effects.len() == 1
                    && effects[0]["operation"] == "create_item"
                    && effects[0]["duration_selection"] == "uniform_integer_seconds"
                    && effects[0].get("pvp_safe_item").is_some()
            }),
        (
            Carrier::Rune {
                item: item @ (3148 | 3178 | 3197),
                ..
            },
            Execution::NativeProfile(profile),
        ) => {
            // docs/reference/spells/utility-runes-2026-10-29.md:9,12:
            // the support runes use the existing qualified tile-item owner.
            let native = &profile.spell()["execution"]["native_behavior"];
            native["key"] == "tile_item_operation"
                && native["parameters"]["operation"]
                    == match *item {
                        // Crystal 201189f8 data/scripts/runes/destroy_field_rune.lua:6-24.
                        3148 => "remove_field",
                        3178 => "mimic_item",
                        _ => "disintegrate",
                    }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch_plans::ordinary_combat::test_source;

    #[test]
    fn intense_healing_is_admitted_as_a_direct_rune() {
        let mut spell = test_source("candidate:spell/rune/intense_healing_rune");
        assert!(direct_rune(&spell));
        spell.allowed_targets = AllowedTargets::Any;
        assert!(!direct_rune(&spell));
    }

    #[test]
    fn intense_healing_rejects_owned_summons_and_other_players() {
        use crate::target::{AllowedTargetsExt, CastTarget};

        let spell = test_source("candidate:spell/rune/intense_healing_rune");
        let rule = target_rule(&spell);
        let mut target = CastTarget {
            caster: 1,
            creature: 2,
            actor: String::new(),
            master: Some(1),
        };
        assert!(
            !rule.allows(&target),
            "Intense Healing admitted an owned summon"
        );
        target.master = None;
        assert!(!rule.allows(&target));
        target.creature = target.caster;
        assert!(rule.allows(&target));
    }

    #[test]
    fn stalagmite_is_admitted_as_a_direct_rune() {
        let spell = test_source("candidate:spell/rune/stalagmite_rune");
        assert!(direct_rune(&spell));
    }

    #[test]
    fn engenc_training_missile_is_direct_only_with_qualified_damage_effects() {
        let mut spell = test_source("candidate:spell/rune/lightest_magic_missile_rune");
        assert!(direct_rune(&spell));
        spell.execution = Execution::Effects(Vec::new());
        assert!(!direct_rune(&spell));
        let mut other = test_source("candidate:spell/rune/lightest_magic_missile_rune");
        if let Carrier::Rune { item, .. } = &mut other.carrier {
            *item = 17513;
        }
        assert!(!direct_rune(&other));
    }
}
