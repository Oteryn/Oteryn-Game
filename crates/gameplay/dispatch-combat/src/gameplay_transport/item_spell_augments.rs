//! Numerical Item and Wheel contributions from the same fenced cast snapshot.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReductionsContent {
    #[serde(borrow)]
    pub stages: Vec<(&'static str, u8)>,
    pub individual_us: u64,
    pub focus_us: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static REDUCTIONS: std::sync::LazyLock<ReductionsContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/combat/wheel-cooldowns.json"
    ))
    .expect("invalid combat/wheel-cooldowns content")
});

#[test]
fn load_reductions_content() {
    assert!(!REDUCTIONS.stages.is_empty());
}

pub mod leech_projection;

use crate::spell::SpellDefinition;
use crate::spell::cast::PlayerSpellState;
use crate::spell::owned_cast_facts::OwnedCastFacts;
use oteryn_gameplay_content::content::item_spell_augments::{
    ItemSpellAugment, ItemSpellAugmentKind as K,
};
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;
pub fn world_event_leech(runtime: &crate::foundation::ChannelRuntimeV1) -> (u16, u16) {
    if runtime.world_event_leech_active(
        oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::unix_ms_now(),
    ) {
        (300, 100)
    } else {
        (0, 0)
    }
}

pub fn selected<'a>(
    owned: &'a OwnedCastFacts,
    spell: &'a SpellDefinition,
) -> impl Iterator<Item = &'a ItemSpellAugment> {
    owned
        .magnitude()
        .into_iter()
        .flat_map(|a| &a.item_augments)
        .filter(move |a| {
            matches!(spell.carrier, crate::spell::Carrier::Instant { .. })
                && a.spell.eq_ignore_ascii_case(&spell.name)
        })
}

pub fn cooldown(
    owned: &OwnedCastFacts,
    spell: &SpellDefinition,
    next: &mut PlayerSpellState,
    anchor: &mut crate::spell::combat_batch::SpellAnchor,
    now: SemanticTimeMicros,
) -> Result<(), SpellCastDisposition> {
    let item_reduction = selected(owned, spell)
        .filter(|a| a.kind == K::Cooldown)
        .try_fold(0u64, |sum, a| sum.checked_add(u64::from(a.value) * 1000))
        .ok_or(SpellCastDisposition::Rejected)?;
    // News 8944: Mystic Repulse I and Thousand Fist Blows II each remove
    // four seconds. Read the current allocation at cast time, including its
    // binding/expiry checks; an unavailable projection grants no bonus.
    let wheel_reduction = if matches!(spell.carrier, crate::spell::Carrier::Instant { .. })
        && owned.has_current_wheel(now.get())
    {
        let required_stage = REDUCTIONS
            .stages
            .iter()
            .find_map(|&(name, stage)| (spell.name == name).then_some(stage));
        if let Some(required_stage) = required_stage {
            let stage = owned
                .wheel_stage(&spell.name, now.get())
                .map_err(|_| SpellCastDisposition::Rejected)?;
            if stage >= required_stage {
                REDUCTIONS.individual_us
            } else {
                0
            }
        } else {
            0
        }
    } else {
        0
    };
    // Crystal spells.cpp:776,785-786: gems reduce only the named individual
    // timer; the existing half-base floor applies after all individual reductions.
    let gem_reduction =
        u64::try_from(owned.current_wheel_effects(now.get()).map_or(0, |effects| {
            effects.gem_value_milli("cooldown_reduction", &spell.name)
        }))
        .ok()
        .and_then(|millis| millis.checked_mul(1_000))
        .ok_or(SpellCastDisposition::Rejected)?;
    let reduction = item_reduction
        .checked_add(wheel_reduction)
        .and_then(|value| value.checked_add(gem_reduction))
        .ok_or(SpellCastDisposition::Rejected)?;
    if reduction > 0 {
        let current = next
            .cooldowns
            .spell_ready_at(&spell.key)
            .ok_or(SpellCastDisposition::Rejected)?;
        let duration = current
            .get()
            .saturating_sub(now.get())
            .saturating_sub(reduction)
            .max(spell.cooldown_micros / 2);
        next.cooldowns.spells.insert(
            spell.key.clone(),
            now.checked_add(duration)
                .map_err(|_| SpellCastDisposition::Rejected)?,
        );
        anchor.cooldown_deadlines = next.cooldowns.canonical_deadlines();
    }
    // Crystal201189f spells.cpp:805-820: Focus is a secondary-group reduction;
    // unlike individual cooldowns it has no half-base floor.
    if let Some(group) = spell.groups.get(1).filter(|group| group.key == "focus")
        && owned
            .current_wheel_effects(now.get())
            .is_some_and(|effects| effects.active_unique_perks.contains("focus_mastery"))
        && let Some(current) = next.cooldowns.group_ready_at(&group.key)
    {
        let duration = current
            .get()
            .saturating_sub(now.get())
            .saturating_sub(REDUCTIONS.focus_us);
        if duration == 0 {
            next.cooldowns.groups.remove(&group.key);
        } else {
            next.cooldowns.groups.insert(
                group.key.clone(),
                now.checked_add(duration)
                    .map_err(|_| SpellCastDisposition::Rejected)?,
            );
        }
        anchor.cooldown_deadlines = next.cooldowns.canonical_deadlines();
    }
    Ok(())
}

pub fn leech(
    owned: &OwnedCastFacts,
    spell: &SpellDefinition,
    before: &PlayerSpellState,
    now: SemanticTimeMicros,
    world: (u16, u16),
) -> (u32, u32) {
    // Equipment leeches on ordinary damage spells
    // even when this spell has no spell-specific leech augment.
    let base = before.equipped_offence();
    let mut rates = (
        u32::from(base.life_leech) + u32::from(world.0),
        u32::from(base.mana_leech) + u32::from(world.1),
    );
    if let Some(effects) = owned.current_wheel_effects(now.get()) {
        rates.0 = rates
            .0
            .saturating_add(effects.life_leech_hundredths_percent);
        rates.1 = rates
            .1
            .saturating_add(effects.mana_leech_hundredths_percent);
    }
    for a in selected(owned, spell) {
        match a.kind {
            K::LifeLeech => rates.0 = rates.0.saturating_add(a.value),
            K::ManaLeech => rates.1 = rates.1.saturating_add(a.value),
            _ => {}
        }
    }
    rates
}

pub fn alters_base(owned: &OwnedCastFacts, spell: &SpellDefinition) -> bool {
    selected(owned, spell).any(|a| a.value > 0 && matches!(a.kind, K::BaseDamage | K::BaseHealing))
}
