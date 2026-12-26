//! Pure carrier eligibility for the gated legacy USE qualification.
use super::ordinary_combat::has_world_geometry;
use oteryn_gameplay_content::content::spell_data::target::AllowedTargets;
use oteryn_gameplay_content::content::spell_data::{
    Carrier, Execution, SpellDefinition, SpellEffect,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RuneItems<'a> {
    intense: u32,
    ultimate: u32,
    antidote: u32,
    paralyze: u32,
    damage: [u32; 9],
    #[serde(borrow)]
    summon: [(u32, &'a str); 2],
    fields: [u32; 9],
    barriers: [u32; 2],
    #[serde(borrow)]
    utility: [(u32, &'a str); 3],
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static RUNE_ITEMS: std::sync::LazyLock<RuneItems<'static>> = std::sync::LazyLock::new(|| {
    let data: RuneItems = serde_json::from_str(include_str!(
        "../../../../../content/combat/rune-items.json"
    ))
    .expect("invalid rune-items content");
    assert!(
        [data.intense, data.ultimate, data.antidote, data.paralyze]
            .iter()
            .chain(&data.damage)
            .chain(data.summon.iter().map(|row| &row.0))
            .chain(&data.fields)
            .chain(&data.barriers)
            .chain(data.utility.iter().map(|row| &row.0))
            .all(|&item| item > 0)
    );
    data
});

#[test]
fn loads_rune_items() {
    std::sync::LazyLock::force(&RUNE_ITEMS);
}

/// Narrow the ordinary healing rune target rule to the caster. The cast owner widens Ultimate
/// Healing to `Any` once it has resolved a player target; that widening stays in force.
pub fn target_rule(spell: &SpellDefinition) -> AllowedTargets {
    match spell.carrier {
        Carrier::Rune { item, .. } if item == RUNE_ITEMS.intense => AllowedTargets::SelfOnly,
        Carrier::Rune { item, .. }
            if item == RUNE_ITEMS.ultimate && spell.allowed_targets != AllowedTargets::Any =>
        {
            AllowedTargets::SelfOnly
        }
        _ => spell.allowed_targets,
    }
}

/// Ultimate Healing uses the same direct heal and dispel shape as Intense Healing.
pub fn ultimate_healing(spell: &SpellDefinition) -> bool {
    matches!(spell.carrier, Carrier::Rune { item, .. } if item==RUNE_ITEMS.ultimate)
        && direct_healing(spell)
}

/// Friendly entity-target runes. Antidote's Canary and Crystal scripts target a creature
/// and only dispel poison; Intense Healing keeps its separate self-only rule.
pub fn player_support_rune(spell: &SpellDefinition) -> bool {
    ultimate_healing(spell)
        || (matches!(spell.carrier, Carrier::Rune { item, .. } if item==RUNE_ITEMS.antidote)
            && !spell.aggressive
            && spell.needs_target
            && !has_world_geometry(spell)
            && matches!(&spell.execution, Execution::Effects(effects)
                if matches!(effects.as_slice(), [SpellEffect::RemoveCondition { condition }]
                    if condition == "poison")))
}

fn direct_healing(spell: &SpellDefinition) -> bool {
    !spell.aggressive
        && spell.needs_target
        && matches!(
            spell.allowed_targets,
            AllowedTargets::SelfOnly | AllowedTargets::SelfOrOwnSummons
        )
        && !has_world_geometry(spell)
        && matches!(
            &spell.execution,
            Execution::Effects(effects) if matches!(
                effects.as_slice(),
                [SpellEffect::Heal { .. }, SpellEffect::RemoveCondition { condition }]
                    if condition == "paralyze"
            )
        )
}

/// Classify the ordinary damage runes admitted by USE. The combat owner checks PvP legality.
pub fn selects_player_for_damage(spell: &SpellDefinition) -> bool {
    spell.aggressive
        && spell.needs_target
        && matches!(spell.carrier, Carrier::Rune { item, .. } if RUNE_ITEMS.damage.contains(&item))
        && !has_world_geometry(spell)
        && matches!(&spell.execution, Execution::Effects(effects)
            if !effects.is_empty()
                && effects.iter().all(|effect| matches!(effect, SpellEffect::Damage { .. })))
}

/// Rune families implemented by the admitted USE adapter. Geometry, source Item
/// policy, World policy and payment remain qualified by the existing cast owner.
pub fn direct_rune(spell: &SpellDefinition) -> bool {
    if selects_player_for_damage(spell) || player_support_rune(spell) {
        return true;
    }
    match (&spell.carrier, &spell.execution) {
        (Carrier::Rune { item, .. }, _) if *item == RUNE_ITEMS.intense => direct_healing(spell),
        (Carrier::Rune { item, .. }, Execution::Effects(effects))
            if *item == RUNE_ITEMS.paralyze =>
        {
            !has_world_geometry(spell)
                && effects.len() == 1
                && effects.iter().all(|effect| {
                    matches!(effect, SpellEffect::ResolvedOther { profile, .. }
                        if profile.operation == "condition"
                            && profile.condition.as_ref().is_some_and(|c| c.kind == "paralyze"))
                })
        }
        (Carrier::Rune { item, .. }, Execution::Effects(effects))
            if RUNE_ITEMS.fields.contains(item) =>
        {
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
        (Carrier::Rune { item, .. }, Execution::NativeProfile(profile))
            if RUNE_ITEMS.barriers.contains(item) =>
        {
            profile.dependencies()["effects"]
                .as_array()
                .is_some_and(|effects| {
                    effects.len() == 1
                        && effects[0]["operation"] == "create_item"
                        && effects[0]["duration_selection"] == "uniform_integer_seconds"
                        && effects[0].get("pvp_safe_item").is_some()
                })
        }
        (Carrier::Rune { item, .. }, Execution::NativeProfile(profile)) => {
            let native = &profile.spell()["execution"]["native_behavior"];
            match native["key"].as_str() {
                Some("acquire_summon") => RUNE_ITEMS
                    .summon
                    .iter()
                    .any(|(id, source)| id == item && native["parameters"]["source"] == *source),
                // docs/reference/spells/utility-runes-2026-10-29.md:9,12
                Some("tile_item_operation") => RUNE_ITEMS.utility.iter().any(|(id, operation)| {
                    id == item && native["parameters"]["operation"] == *operation
                }),
                _ => false,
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
    fn friendly_player_runes_have_qualified_effects() {
        for name in ["ultimate_healing_rune", "antidote_rune"] {
            let spell = test_source(&format!("candidate:spell/rune/{name}"));
            assert!(player_support_rune(&spell), "{name}");
            assert!(direct_rune(&spell), "{name} must support tile-targeted USE");
        }
        for name in [
            "intense_healing_rune",
            "sudden_death_rune",
            "convince_creature_rune",
        ] {
            let spell = test_source(&format!("candidate:spell/rune/{name}"));
            assert!(!player_support_rune(&spell), "{name}");
        }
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
    fn ultimate_healing_reaches_another_player_only_when_widened() {
        use crate::target::{AllowedTargetsExt, CastTarget};

        let mut spell = test_source("candidate:spell/rune/ultimate_healing_rune");
        let target = CastTarget {
            caster: 1,
            creature: 2,
            actor: String::new(),
            master: None,
        };
        assert!(!target_rule(&spell).allows(&target));
        spell.allowed_targets = AllowedTargets::Any;
        assert!(target_rule(&spell).allows(&target));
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
