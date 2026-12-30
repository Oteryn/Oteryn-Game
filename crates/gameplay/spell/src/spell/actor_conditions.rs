//! Mutators of the real PlayerSpellState condition/vitals successor. The owning
//! Channel transaction qualifies actors and commits its final revision once.
mod item_actions;
pub use item_actions::{
    stage_item_costume, stage_item_curse, stage_item_health_loss, stage_item_poison_cure,
    stage_outfit_end, stage_quest_disguise, stage_quest_disguise_for, stage_timed_outfit,
};

use super::cast::PlayerSpellState;
use super::combat_batch::{AvatarState, OwnerCombatChange};
use super::executable_catalog::EffectProfile;
use oteryn_gameplay_domain::domain::condition::ConditionType;
use oteryn_gameplay_domain::domain::condition::ConditionValues;
use oteryn_gameplay_domain::domain::condition::ConflictKey;
use oteryn_gameplay_foundation::foundation::condition::ApplicationFacts;
use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
use oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind;
use oteryn_gameplay_foundation::foundation::condition::ConditionTick;
use oteryn_gameplay_foundation::foundation::condition::FOOD_REGENERATION_CAP_MS;
use oteryn_gameplay_foundation::foundation::condition::TickFacts;
use oteryn_gameplay_foundation::foundation::condition::TickKind;
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

pub fn has_periodic_damage(state: &PlayerSpellState) -> bool {
    state.conditions.instances().iter().any(|instance| {
        matches!(
            instance.definition().condition_type(),
            ConditionType::DamageOverTime(_) | ConditionType::Agony
        )
    })
}

fn rejected<T>() -> Result<T, SpellCastDisposition> {
    Err(SpellCastDisposition::Rejected)
}
fn now_us(now_ms: u64) -> Result<u64, SpellCastDisposition> {
    now_ms
        .checked_mul(1000)
        .ok_or(SpellCastDisposition::Rejected)
}
fn apply_definition(
    state: &mut PlayerSpellState,
    definition: ConditionDefinition,
    now_ms: u64,
    shield_capacity: u32,
) -> Result<(), SpellCastDisposition> {
    apply_definition_at(state, definition, now_us(now_ms)?, shield_capacity)
}

fn apply_definition_at(
    state: &mut PlayerSpellState,
    definition: ConditionDefinition,
    now: u64,
    shield_capacity: u32,
) -> Result<(), SpellCastDisposition> {
    // All definitions admitted here are fixed and make no random decision. This
    // inert context cannot grant authority; the outer owner already proves it.
    let root = GameplayDecisionRoot::from_bytes([0; 32]);
    let facts = ApplicationFacts {
        now,
        base_speed: u16::try_from(state.base_speed).map_err(|_| SpellCastDisposition::Rejected)?,
        mana_shield_capacity: shield_capacity,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes([0; 16]),
    };
    match state
        .conditions
        .apply(&definition, None, ConditionSourceKind::SelfUse, &[], &facts)
    {
        Ok(_) | Err(oteryn_gameplay_domain::domain::condition::ConditionRefusal::KeptCurrent) => {
            Ok(())
        }
        Err(_) => Err(SpellCastDisposition::Rejected),
    }
}
fn definition(
    key: &str,
    values: ConditionValues,
) -> Result<ConditionDefinition, SpellCastDisposition> {
    ConditionDefinition::new(key, 1, values).ok_or(SpellCastDisposition::Rejected)
}
pub fn supports_condition_change(change: &OwnerCombatChange) -> bool {
    match change {
        OwnerCombatChange::Avatar(_)
        | OwnerCombatChange::ManaShield(_)
        | OwnerCombatChange::ConsumeManaShield { .. }
        | OwnerCombatChange::DispelParalysis => true,
        OwnerCombatChange::PlayerConditions { .. }
        | OwnerCombatChange::Damage { .. }
        | OwnerCombatChange::DamageWithHealing { .. }
        | OwnerCombatChange::Heal { .. }
        | OwnerCombatChange::MonsterAi(_)
        | OwnerCombatChange::CompanionMaster(_)
        | OwnerCombatChange::CompanionConditions(_) => false,
    }
}
fn apply_avatar_conditions(
    state: &mut PlayerSpellState,
    avatar: &AvatarState,
    selection: Option<oteryn_gameplay_domain::domain::appearance::AppearanceSelection<String>>,
    now: u64,
) -> Result<(), SpellCastDisposition> {
    let duration_ms = avatar
        .expires_ms
        .checked_sub(now / 1_000)
        .and_then(|duration| u32::try_from(duration).ok())
        .ok_or(SpellCastDisposition::Rejected)?;
    apply_definition_at(
        state,
        definition(
            "spell.avatar.attributes",
            ConditionValues::Attributes {
                duration_ms,
                critical_chance_percent: avatar.critical_chance_percent,
                critical_extra_percentage_points: avatar.critical_extra_percentage_points,
                damage_dealt_percent: 100,
                incoming_reduction_percent: avatar.incoming_reduction_percent,
            },
        )?,
        now,
        0,
    )?;
    let mut outfit = definition(
        "spell.avatar.outfit",
        ConditionValues::Outfit {
            duration_ms,
            look_type: avatar.outfit_look_type,
        },
    )?;
    if let Some(selection) = selection {
        outfit = outfit
            .with_appearance(selection)
            .ok_or(SpellCastDisposition::Rejected)?;
    }
    apply_definition_at(state, outfit, now, 0)
}

pub fn avatar_active(state: &PlayerSpellState, now: u64) -> bool {
    use oteryn_gameplay_domain::domain::condition::ConflictKey;
    [
        (ConflictKey::Attributes, "spell.avatar.attributes"),
        (ConflictKey::Outfit, "spell.avatar.outfit"),
    ]
    .into_iter()
    .any(|(key, definition)| {
        state
            .conditions
            .active_at(key, now)
            .is_some_and(|condition| condition.definition().key() == definition)
    })
}

/// Stage the forge proc on the exact owner clock. The usual Avatar condition
/// definitions supply its outfit, combat attributes, and expiry.
pub fn stage_forge_avatar(
    state: &PlayerSpellState,
    avatar: &AvatarState,
    selection: Option<oteryn_gameplay_domain::domain::appearance::AppearanceSelection<String>>,
    now: u64,
) -> Result<PlayerSpellState, SpellCastDisposition> {
    if avatar_active(state, now) || !state.conditions.accepts_time(now) || state.health == 0 {
        return rejected();
    }
    let mut next = state.clone();
    apply_avatar_conditions(&mut next, avatar, selection, now)?;
    next.advance_batch_revision()?;
    Ok(next)
}

pub fn apply_combat_change(
    state: &mut PlayerSpellState,
    change: &OwnerCombatChange,
    now_ms: u64,
) -> Result<(), SpellCastDisposition> {
    let mut staged = state.clone();
    match change {
        OwnerCombatChange::Avatar(v) => {
            apply_avatar_conditions(&mut staged, v, None, now_us(now_ms)?)?;
        }
        OwnerCombatChange::ManaShield(v) => {
            if v.capacity == 0 || v.capacity > staged.facts.max_mana {
                return rejected();
            }
            let duration_ms = u32::try_from(
                v.expires_ms
                    .checked_sub(now_ms)
                    .ok_or(SpellCastDisposition::Rejected)?,
            )
            .map_err(|_| SpellCastDisposition::Rejected)?;
            apply_definition(
                &mut staged,
                definition(
                    "spell.mana_shield",
                    ConditionValues::ManaShield { duration_ms },
                )?,
                now_ms,
                v.capacity,
            )?;
        }
        OwnerCombatChange::ConsumeManaShield {
            expected_capacity,
            amount,
        } => {
            let mana = staged
                .mana
                .checked_sub(*amount)
                .ok_or(SpellCastDisposition::NotEnoughMana)?;
            staged
                .conditions
                .consume_mana_shield(now_us(now_ms)?, *expected_capacity, *amount)
                .map_err(|_| SpellCastDisposition::Rejected)?;
            staged.mana = mana;
            if mana == 0 {
                staged.conditions.remove_type(ConditionType::ManaShield);
            }
        }
        OwnerCombatChange::DispelParalysis => {
            staged.conditions.remove_type(ConditionType::Paralysis);
        }
        OwnerCombatChange::PlayerConditions { .. }
        | OwnerCombatChange::Damage { .. }
        | OwnerCombatChange::DamageWithHealing { .. }
        | OwnerCombatChange::Heal { .. }
        | OwnerCombatChange::MonsterAi(_)
        | OwnerCombatChange::CompanionMaster(_)
        | OwnerCombatChange::CompanionConditions(_) => return rejected(),
    }
    *state = staged;
    Ok(())
}
/// The compiler supplies the complete immutable EffectProfile. Refuse every
/// field outside these supported condition shapes before changing actor state.
pub fn apply_effect(
    state: &mut PlayerSpellState,
    profile: &EffectProfile,
    now_ms: u64,
) -> Result<(), SpellCastDisposition> {
    let dependencies = super::executable_catalog::DependencyProfile {
        abilities: Vec::new(),
        effects: Vec::new(),
        formulas: Vec::new(),
    };
    let definition = condition_definition(profile, &dependencies)?;
    let mut staged = state.clone();
    apply_definition(&mut staged, definition, now_ms, 0)?;
    *state = staged;
    Ok(())
}

fn source_condition_kind(
    key: &str,
) -> Result<oteryn_gameplay_domain::domain::condition::ConditionType, SpellCastDisposition> {
    use oteryn_gameplay_domain::domain::condition::ConditionType as T;
    use oteryn_gameplay_domain::domain::condition::DotElement as E;
    Ok(match key {
        "paralyze" => T::Paralysis,
        "manashield" => T::ManaShield,
        "poison" => T::DamageOverTime(E::Poison),
        "fire" => T::DamageOverTime(E::Fire),
        "energy" => T::DamageOverTime(E::Energy),
        "bleeding" => T::DamageOverTime(E::Bleeding),
        "cursed" => T::DamageOverTime(E::Cursed),
        "dazzled" => T::DamageOverTime(E::Dazzled),
        "invisible" => T::Invisible,
        _ => return rejected(),
    })
}
pub fn condition_definition(
    profile: &EffectProfile,
    dependencies: &crate::spell::executable_catalog::DependencyProfile,
) -> Result<
    oteryn_gameplay_foundation::foundation::condition::ConditionDefinition,
    SpellCastDisposition,
> {
    use oteryn_gameplay_domain::domain::condition::ConditionValues as V;
    use oteryn_gameplay_domain::domain::condition::DotSequenceStep;
    use oteryn_gameplay_domain::domain::condition::MAX_DOT_SEQUENCE_STEPS;
    use oteryn_gameplay_domain::domain::condition::SpeedRange;
    use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
    if profile.operation != "condition"
        || profile.formula.is_some()
        || profile.damage_type.is_some()
        || profile.created_item.is_some()
        || profile.removed_condition.is_some()
        || profile.mitigated_by.is_some()
        || profile.pvp_safe_item.is_some()
        || profile.duration_range_ms.is_some()
        || profile.duration_selection.is_some()
        || profile.safe_world_type.is_some()
        || profile.refuse_on.is_some()
        || profile.description_template.is_some()
    {
        return rejected();
    }
    let c = profile
        .condition
        .as_ref()
        .ok_or(SpellCastDisposition::Rejected)?;
    let shapes = [
        c.attribute_modifiers.is_some(),
        c.regeneration.is_some(),
        c.light.is_some(),
        c.speed_formula.is_some(),
        c.damage_over_time.is_some(),
    ];
    if shapes.iter().filter(|v| **v).count() != usize::from(c.kind != "invisible") {
        return rejected();
    }
    let duration = || profile.duration_ms.ok_or(SpellCastDisposition::Rejected);
    let values = if let Some(dot) = &c.damage_over_time {
        if c.lifetime != "damage_schedule"
            || profile.duration_ms.is_some()
            || dot.tick_profile != "fixed"
            || dot.first_tick != "after_interval"
            || dot.fixed_ticks.len() > MAX_DOT_SEQUENCE_STEPS
        {
            return rejected();
        }
        let oteryn_gameplay_domain::domain::condition::ConditionType::DamageOverTime(element) =
            source_condition_kind(&c.kind)?
        else {
            return rejected();
        };
        let mut steps = [DotSequenceStep::default(); MAX_DOT_SEQUENCE_STEPS];
        for (slot, tick) in steps.iter_mut().zip(&dot.fixed_ticks) {
            *slot = DotSequenceStep {
                amount: u32::try_from(tick.amount).map_err(|_| SpellCastDisposition::Rejected)?,
                interval_ms: tick.interval_ms,
                repetitions: tick.count,
            };
        }
        V::DamageSequence {
            element,
            steps,
            len: u8::try_from(dot.fixed_ticks.len()).map_err(|_| SpellCastDisposition::Rejected)?,
            delayed: true,
        }
    } else {
        if c.lifetime != "fixed_duration" {
            return rejected();
        }
        match c.kind.as_str() {
            "invisible" => V::Invisible {
                duration_ms: duration()?,
            },
            "light" => {
                let l = c.light.as_ref().ok_or(SpellCastDisposition::Rejected)?;
                V::SpellLight {
                    duration_ms: duration()?,
                    level: u8::try_from(l.level).map_err(|_| SpellCastDisposition::Rejected)?,
                    color: u8::try_from(l.color).map_err(|_| SpellCastDisposition::Rejected)?,
                }
            }
            "regeneration" => {
                let r = c
                    .regeneration
                    .as_ref()
                    .ok_or(SpellCastDisposition::Rejected)?;
                V::SpellRegeneration {
                    sub_id: u32::from(qualified_regeneration_sub_id(profile)?),
                    duration_ms: duration()?,
                    health_gain: r.health_gain.unwrap_or(0),
                    health_interval_ms: r
                        .health_interval_ms
                        .or(r.mana_interval_ms)
                        .ok_or(SpellCastDisposition::Rejected)?,
                    mana_gain: r.mana_gain.unwrap_or(0),
                    mana_interval_ms: r
                        .mana_interval_ms
                        .or(r.health_interval_ms)
                        .ok_or(SpellCastDisposition::Rejected)?,
                }
            }
            "attributes" => {
                let sub_id = qualified_skill_sub_id(profile)?;
                let mut magic_level = 0;
                let mut fist = 0;
                let mut melee = 0;
                let mut distance = 0;
                let mut shielding = 0;
                let mut seen = std::collections::BTreeSet::new();
                for modifier in c
                    .attribute_modifiers
                    .as_ref()
                    .ok_or(SpellCastDisposition::Rejected)?
                {
                    if modifier.mode != "add" || !seen.insert(modifier.attribute.as_str()) {
                        return rejected();
                    }
                    let value = i32::try_from(modifier.value)
                        .map_err(|_| SpellCastDisposition::Rejected)?;
                    match modifier.attribute.as_str() {
                        "stat_magicpoints" => magic_level = value,
                        "skill_fist" => fist = value,
                        "skill_melee" => melee = value,
                        "skill_distance" => distance = value,
                        "skill_shield" => shielding = value,
                        _ => return rejected(),
                    }
                }
                V::SpellSkills {
                    duration_ms: duration()?,
                    sub_id,
                    magic_level,
                    fist,
                    melee,
                    distance,
                    shielding,
                }
            }
            "paralyze" => {
                let reference = c
                    .speed_formula
                    .as_ref()
                    .ok_or(SpellCastDisposition::Rejected)?;
                if reference.family != "Formula" {
                    return rejected();
                }
                let f = dependencies
                    .formulas
                    .iter()
                    .find(|f| {
                        f.identity.key == reference.key && f.identity.revision == reference.revision
                    })
                    .filter(|f| {
                        f.kind == "speed_modifier"
                            && f.inputs.is_none()
                            && f.minimum.is_none()
                            && f.maximum.is_none()
                    })
                    .and_then(|f| f.speed.as_ref())
                    .ok_or(SpellCastDisposition::Rejected)?;
                let coeff=|ratio:&crate::spell::executable_catalog::Fraction| -> Result<i32,SpellCastDisposition> {
                    if ratio.denominator==0 { return rejected(); }
                    let scaled=i128::from(ratio.numerator)*1000;
                    let denominator=i128::from(ratio.denominator);
                    if scaled%denominator!=0 { return rejected(); }
                    i32::try_from(scaled/denominator).map_err(|_|SpellCastDisposition::Rejected)
                };
                V::Speed {
                    paralysis: true,
                    duration_ms: duration()?,
                    range: SpeedRange {
                        a_min: coeff(&f.minimum_multiplier)?,
                        a_max: coeff(&f.maximum_multiplier)?,
                        b_min: i32::try_from(f.minimum_offset)
                            .map_err(|_| SpellCastDisposition::Rejected)?,
                        b_max: i32::try_from(f.maximum_offset)
                            .map_err(|_| SpellCastDisposition::Rejected)?,
                    },
                }
            }
            _ => return rejected(),
        }
    };
    ConditionDefinition::new(&profile.identity.key, 1, values).ok_or(SpellCastDisposition::Rejected)
}

// Frozen Canary party files explicitly set attributes subid1/2/3. The compiler's
// admitted effects omit that field, so qualify the captured identity, not modifier shape.
fn qualified_skill_sub_id(profile: &EffectProfile) -> Result<u8, SpellCastDisposition> {
    if profile.identity.revision != "spell-p2-r20" {
        return rejected();
    }
    match profile.identity.key.as_str() {
        "candidate:spell/train_party/effect-attributes" => Ok(1),
        "candidate:spell/protect_party/effect-attributes" => Ok(2),
        "candidate:spell/enchant_party/effect-attributes" => Ok(3),
        // Other attributes need a source-qualified subid; absence never guesses coexistence.
        _ => rejected(),
    }
}
fn qualified_regeneration_sub_id(profile: &EffectProfile) -> Result<u8, SpellCastDisposition> {
    match profile.identity.key.as_str() {
        "candidate:spell/heal_party/effect-regeneration"
        | "candidate:spell/enlighten_party/effect-regeneration" => {
            if profile.identity.revision == "spell-p2-r20" {
                Ok(1)
            } else {
                rejected()
            }
        }
        _ => Ok(0),
    }
}

pub fn apply_appearance(
    state: &mut PlayerSpellState,
    selection: crate::domain::appearance::AppearanceSelection<String>,
    look_type: u32,
    duration_ms: u32,
    now_ms: u64,
) -> Result<(), SpellCastDisposition> {
    let definition = definition(
        "spell.temporary.outfit",
        ConditionValues::Outfit {
            duration_ms,
            look_type,
        },
    )?
    .with_appearance(selection)
    .ok_or(SpellCastDisposition::Rejected)?;
    let mut staged = state.clone();
    apply_definition(&mut staged, definition, now_ms, 0)?;
    *state = staged;
    Ok(())
}
/// Cancel Magic Shield requires an active shield before committing the cast payment.
pub fn remove_condition_at(
    state: &mut PlayerSpellState,
    name: &str,
    now_us: u64,
) -> Result<bool, SpellCastDisposition> {
    if name == "manashield" {
        require_active_mana_shield(&state.conditions, now_us)?;
    }
    remove_condition(state, name)
}

/// The same real store predicate is shared by both cast consumers. It neither
/// removes the condition nor grants current actor or payment authority.
pub fn require_active_mana_shield<S: Clone>(
    store: &oteryn_gameplay_foundation::foundation::condition::ConditionStore<S>,
    now_us: u64,
) -> Result<(), SpellCastDisposition> {
    if !store.accepts_time(now_us) {
        return rejected();
    }
    if store
        .mana_shield_at(now_us)
        .is_none_or(|capacity| capacity == 0)
    {
        return Err(SpellCastDisposition::TargetIllegal);
    }
    Ok(())
}

pub fn remove_condition(
    state: &mut PlayerSpellState,
    name: &str,
) -> Result<bool, SpellCastDisposition> {
    use oteryn_gameplay_domain::domain::condition::DotElement;
    let kind = match name {
        "poison" => ConditionType::DamageOverTime(DotElement::Poison),
        "fire" => ConditionType::DamageOverTime(DotElement::Fire),
        "energy" => ConditionType::DamageOverTime(DotElement::Energy),
        "bleeding" => ConditionType::DamageOverTime(DotElement::Bleeding),
        "drown" => ConditionType::DamageOverTime(DotElement::Drown),
        "freezing" => ConditionType::DamageOverTime(DotElement::Freezing),
        "dazzled" => ConditionType::DamageOverTime(DotElement::Dazzled),
        "cursed" => ConditionType::DamageOverTime(DotElement::Cursed),
        "paralysis" | "paralyze" => ConditionType::Paralysis,
        "manashield" => ConditionType::ManaShield,
        _ => return rejected(),
    };
    Ok(state.conditions.remove_type(kind))
}
/// Returns every non-regeneration tick, including refused DOT ticks, to the
/// actual combat owner. It never directly applies periodic damage to player HP.
pub fn tick(
    state: &mut PlayerSpellState,
    now_ms: u64,
    facts: TickFacts,
) -> Result<Vec<ConditionTick<String>>, SpellCastDisposition> {
    tick_inner(state, now_us(now_ms)?, facts, true)
}
/// Run just this regeneration's ticks and expiry, leaving the other actor clocks alone.
pub fn tick_spell_regeneration(
    state: &mut PlayerSpellState,
    now: u64,
    key: &str,
) -> Result<(), SpellCastDisposition> {
    let now = now_us(now / 1_000)?;
    if state.health == 0 || !state.conditions.accepts_time(now) {
        return Ok(());
    }
    let mut staged = state.clone();
    for tick in staged.conditions.take_due_spell_regeneration(now, key) {
        if let TickKind::SpellRegeneration {
            health_gain,
            mana_gain,
            suppressed: false,
        } = tick.kind
        {
            apply_spell_regeneration_pulse(&mut staged, health_gain, mana_gain);
        }
    }
    if staged.conditions.instances() != state.conditions.instances()
        || staged.vitals() != state.vitals()
    {
        staged.revision = state
            .revision
            .checked_add(1)
            .ok_or(SpellCastDisposition::Rejected)?;
        *state = staged;
    }
    Ok(())
}

fn apply_spell_regeneration_pulse(state: &mut PlayerSpellState, health_gain: u32, mana_gain: u32) {
    if state.health > 0 {
        state.health = state
            .health
            .saturating_add(health_gain)
            .min(state.facts.max_health);
        state.mana = state
            .mana
            .saturating_add(mana_gain)
            .min(state.facts.max_mana);
    }
}

fn tick_inner(
    state: &mut PlayerSpellState,
    now: u64,
    facts: TickFacts,
    damage: bool,
) -> Result<Vec<ConditionTick<String>>, SpellCastDisposition> {
    if !state.conditions.accepts_time(now)
        || state.health > state.facts.max_health
        || state.mana > state.facts.max_mana
    {
        return rejected();
    }
    let mut staged = state.clone();
    // Regeneration schedules its next credit from the sampled millisecond.
    let regeneration_now = now - now % 1_000;
    super::food_regeneration::step_due(&mut staged, regeneration_now, facts.in_protection_zone);
    let mut combat = Vec::new();
    let ticks = staged
        .conditions
        .take_due_in_player_pass(now, facts, damage);
    for tick in ticks {
        match tick.kind {
            TickKind::SpellRegeneration {
                health_gain,
                mana_gain,
                suppressed,
            } => {
                if !suppressed {
                    apply_spell_regeneration_pulse(&mut staged, health_gain, mana_gain);
                }
            }
            TickKind::Regeneration {
                key: oteryn_gameplay_domain::domain::condition::ConflictKey::FoodRegeneration,
                suppressed: _,
            } => {
                // The food condition owns saturation duration. The always-on clock above owns
                // health and mana credits for completed regeneration periods.
            }
            // Retain the generic refusal handling; NIGHT-W1 #1 permits agony in PZ.
            TickKind::Agony { refused: true, .. } => {}
            TickKind::Agony {
                amount,
                refused: false,
            } => {
                // These cycles record no death and have no PvP legality owner: only a
                // non-lethal hit of creature provenance is dealt here. Any other occurrence
                // goes to the combat owner, which deals it or leaves the pass unchanged.
                let creature = tick.provenance.source_kind == ConditionSourceKind::Creature
                    && tick
                        .provenance
                        .source
                        .as_deref()
                        .is_some_and(|source| source.starts_with("creature:"));
                match creature.then(|| stage_agony_hit(&staged, amount, now)) {
                    Some(Ok((successor, _))) if successor.health > 0 => staged = successor,
                    _ => combat.push(tick),
                }
            }
            TickKind::Damage { .. } | TickKind::Regeneration { .. } => combat.push(tick),
        }
    }
    *state = staged;
    Ok(combat)
}
/// BED-REGEN restores the saved remaining duration, without replaying an item.
pub(super) fn restore_bed_food(
    state: &mut PlayerSpellState,
    remaining_ms: u32,
    now_ms: u64,
) -> Option<()> {
    let food = definition(
        "food.regeneration",
        ConditionValues::FoodRegeneration {
            added_ms: 1,
            interval_ms: super::food_regeneration::FOOD_TICK_MS,
        },
    )
    .ok()?;
    apply_definition(state, food, now_ms, 0).ok()?;
    state
        .conditions
        .restore_bed_food_duration(remaining_ms, now_us(now_ms).ok()?)
}

/// Crystal foods.lua:144–150: the 1,200-second threshold applies only while fed.
/// A zero-second meal checks fullness without creating or changing a condition.
pub fn eat_food(
    state: &mut PlayerSpellState,
    regeneration_seconds: u16,
    now_ms: u64,
) -> Result<(), SpellCastDisposition> {
    if regeneration_seconds == 0 {
        let now = now_us(now_ms)?;
        let remaining_ms = state
            .conditions
            .active_at(ConflictKey::FoodRegeneration, now)
            .and_then(|food| food.remaining_duration_ms(now))
            .and_then(|duration| u32::try_from(duration).ok())
            .unwrap_or(0);
        return if remaining_ms >= FOOD_REGENERATION_CAP_MS {
            rejected()
        } else {
            Ok(())
        };
    }
    let added_ms = u32::from(regeneration_seconds) * 1_000;
    let mut staged = state.clone();
    let food = definition(
        "food.regeneration",
        ConditionValues::FoodRegeneration {
            added_ms,
            interval_ms: super::food_regeneration::FOOD_TICK_MS,
        },
    )?;
    // `Full` is a refusal, not `KeptCurrent`: `apply_definition` maps it to `Rejected`.
    apply_definition(&mut staged, food, now_ms, 0)?;
    *state = staged;
    Ok(())
}
pub fn clear_on_lifecycle(state: &mut PlayerSpellState) {
    // Movement pacification is a removable-on-death condition in Canary, rather than a
    // spell cooldown that survives death. Keep the other spell/group timers unchanged.
    state
        .cooldowns
        .groups
        .remove(oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY);
    state.field_attack_history.clear_on_lifecycle();
    state.conditions.clear_on_death();
    if let Some(monk) = state.monk.as_mut() {
        monk.clear_on_death();
    }
    state.regen_health_ms = 0;
    state.regen_mana_ms = 0;
    state.regen_health_carry = 0;
    state.regen_mana_carry = 0;
    state.regeneration_next_tick_us = None;
    state.soul_window = None;
    if let Some(monk) = state.monk.as_mut() {
        monk.clear_on_death();
    }
}

/// The existing creature-bite vitals owner applies its already qualified damage to the
/// actual player conditions. The HP floor remains D54; shield mana and capacity change
/// together with HP and exactly one player revision.
pub fn stage_creature_hit(
    state: &PlayerSpellState,
    magnitude: u32,
    now: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
    ),
    SpellCastDisposition,
> {
    let magnitude = state
        .after_player_mitigation(magnitude, now)
        .ok_or(SpellCastDisposition::Rejected)?;
    stage_incoming_hit(state, magnitude, now)
}

/// The live physical owner supplies Battle Instinct's shielding to the baseline formula.
pub fn stage_creature_hit_in_world(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    state: &PlayerSpellState,
    magnitude: u32,
    now: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
    ),
    SpellCastDisposition,
> {
    stage_typed_hit_in_world(
        runtime,
        actor,
        state,
        magnitude,
        crate::player_lethal::PlayerHitKind::Mitigated,
        now,
    )
}

/// The real source's element remains bound to its native occurrence/receipt. Generic
/// magnitudes cannot manufacture a resistance type or bypass baseline mitigation.
pub fn stage_typed_hit_in_world(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    state: &PlayerSpellState,
    magnitude: u32,
    kind: crate::player_lethal::PlayerHitKind,
    now: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
    ),
    SpellCastDisposition,
> {
    stage_typed_hit_with_gate(runtime, actor, state, magnitude, kind, now)
        .map(|(next, damage, _)| (next, damage))
}

/// The incoming hit owner supplies a stable occurrence and a target-local ordinal.
pub fn ruse_dodges(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    state: &PlayerSpellState,
    occurrence: &[u8],
    ordinal: u64,
) -> bool {
    ruse_dodges_at(
        runtime.content_pin().server_artifact_digest(),
        actor,
        state,
        occurrence,
        ordinal,
    )
}

/// Ruse check against a content digest captured from the live Channel owner.
pub fn ruse_dodges_at(
    content_digest: [u8; 32],
    actor: crate::foundation::ExactActorRef,
    state: &PlayerSpellState,
    occurrence: &[u8],
    ordinal: u64,
) -> bool {
    use sha2::{Digest, Sha256};
    let gear = state.equipped_offence();
    let bonus = oteryn_gameplay_foundation::scheduled_events::current_rates()
        .overload_profile
        .map_or(0, |event| event.ruse_permyriad());
    if gear.armor_tier == 0 && bonus == 0 {
        return false;
    }
    let hash = Sha256::new()
        .chain_update(actor.placement_identity())
        .chain_update(occurrence)
        .finalize();
    let mut id = [0; 16];
    id.copy_from_slice(&hash[..16]);
    let root = GameplayDecisionRoot::from_bytes(content_digest);
    oteryn_simulation_determinism::deterministic_decision_u64(
        &root,
        DecisionOccurrenceId::from_bytes(id),
        "forge.ruse",
        ordinal,
    )
    .is_ok_and(|entropy| gear.ruse_with_bonus(entropy, bonus))
}

/// Read-only staging reports the admitted post-mitigation health component before shield/Gift.
pub fn stage_typed_hit_with_gate(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    state: &PlayerSpellState,
    magnitude: u32,
    kind: crate::player_lethal::PlayerHitKind,
    now: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
        u32,
    ),
    SpellCastDisposition,
> {
    let dodged =
        magnitude > 0 && ruse_dodges(runtime, actor, state, &now.to_le_bytes(), state.revision());
    stage_typed_hit_after_ruse(runtime, actor, state, magnitude, kind, now, dodged)
}

/// Stage a hit whose occurrence owner has already resolved the Ruse check.
pub fn stage_typed_hit_after_ruse(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    state: &PlayerSpellState,
    magnitude: u32,
    kind: crate::player_lethal::PlayerHitKind,
    now: u64,
    dodged: bool,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
        u32,
    ),
    SpellCastDisposition,
> {
    if dodged {
        return stage_typed_hit_after_ruse_with_shielding(state, magnitude, kind, now, true, 0);
    }
    let bonus = state
        .wheel_battle_instinct(runtime, actor, now)
        .ok_or(SpellCastDisposition::Rejected)?;
    stage_typed_hit_with_shielding(state, magnitude, kind, now, bonus.shielding)
}

/// Stage a resolved Ruse outcome with shielding captured from the live actor owner.
pub fn stage_typed_hit_after_ruse_with_shielding(
    state: &PlayerSpellState,
    magnitude: u32,
    kind: crate::player_lethal::PlayerHitKind,
    now: u64,
    dodged: bool,
    shielding: u32,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
        u32,
    ),
    SpellCastDisposition,
> {
    if dodged {
        if !state.conditions.accepts_time(now)
            || state.health == 0
            || state.health > state.facts.max_health
            || state.mana > state.facts.max_mana
        {
            return rejected();
        }
        return Ok((
            state.clone(),
            crate::ability::creature_bite::floor_creature_damage(state.health, 0),
            0,
        ));
    }
    stage_typed_hit_with_shielding(state, magnitude, kind, now, shielding)
}

/// Apply the numerical hit pipeline using shielding captured from the live
/// actor owner and revalidated before publication.
pub fn stage_typed_hit_with_shielding(
    state: &PlayerSpellState,
    magnitude: u32,
    kind: crate::player_lethal::PlayerHitKind,
    now: u64,
    shielding: u32,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
        u32,
    ),
    SpellCastDisposition,
> {
    let magnitude = state
        .after_player_block(magnitude, kind, shielding, now)
        .ok_or(SpellCastDisposition::Rejected)?;
    stage_hit_with_gate(
        state,
        magnitude,
        now,
        true,
        true,
        None,
        if kind == crate::player_lethal::PlayerHitKind::Undefined {
            HitDelivery::Undefined
        } else {
            HitDelivery::Ordinary
        },
    )
    .map(|(next, damage, breakdown)| (next, damage, breakdown.hit_gate))
}

/// Same source block/final pipeline, at the destination already qualified by the
/// existing movement proof. It does not change position or mint movement authority.
pub fn stage_typed_hit_at_position(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    position: crate::foundation::MovementLocalPosition,
    state: &PlayerSpellState,
    magnitude: u32,
    kind: crate::player_lethal::PlayerHitKind,
    now: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
    ),
    SpellCastDisposition,
> {
    let bonus = state
        .wheel_battle_instinct_at(runtime, actor, position, now)
        .ok_or(SpellCastDisposition::Rejected)?;
    let magnitude = state
        .after_player_block(magnitude, kind, bonus.shielding, now)
        .ok_or(SpellCastDisposition::Rejected)?;
    stage_hit(
        state,
        magnitude,
        now,
        true,
        true,
        None,
        if kind == crate::player_lethal::PlayerHitKind::Undefined {
            HitDelivery::Undefined
        } else {
            HitDelivery::Ordinary
        },
    )
}

/// Numerical final HP stage for an independently qualified preprocessed hit. Dispatch
/// accepts this only beside the magnitude owner's sealed result/state observations.
pub fn stage_preprocessed_player_hit(
    state: &PlayerSpellState,
    magnitude: u32,
    now: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
    ),
    SpellCastDisposition,
> {
    stage_hit(
        state,
        magnitude,
        now,
        true,
        true,
        None,
        HitDelivery::Ordinary,
    )
}

/// Native reflection reaches combatChangeHealth with ORIGIN_NONE after block
/// and Defense Prey. Both components have already been mitigated.
pub fn stage_reflected_player_hit(
    state: &PlayerSpellState,
    primary: u32,
    secondary: u32,
    now: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
        u32,
    ),
    SpellCastDisposition,
> {
    let total = primary
        .checked_add(secondary)
        .ok_or(SpellCastDisposition::Rejected)?;
    stage_hit_with_gate(
        state,
        total,
        now,
        true,
        true,
        Some((primary, secondary)),
        HitDelivery::Reflected,
    )
    .map(|(next, damage, breakdown)| (next, damage, breakdown.primary_applied))
}

/// Stages one qualified split hit and returns its applied primary health damage.
pub fn stage_preprocessed_player_components(
    state: &PlayerSpellState,
    primary: u32,
    secondary: u32,
    now: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
        u32,
    ),
    SpellCastDisposition,
> {
    let total = primary
        .checked_add(secondary)
        .ok_or(SpellCastDisposition::Rejected)?;
    stage_hit_with_gate(
        state,
        total,
        now,
        true,
        true,
        Some((primary, secondary)),
        HitDelivery::Ordinary,
    )
    .map(|(next, damage, breakdown)| (next, damage, breakdown.primary_applied))
}

/// Crystal creature.cpp:842-845 excludes life drain from base mitigation while keeping
/// the subsequent incoming reductions, mana shield and lethal-health owner intact.
pub fn stage_life_drain_hit(
    state: &PlayerSpellState,
    magnitude: u32,
    now: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
    ),
    SpellCastDisposition,
> {
    let magnitude = state.after_wheel_resistance(
        magnitude,
        crate::player_lethal::PlayerHitKind::LifeDrain,
        now,
    );
    stage_incoming_hit(state, magnitude, now)
}

fn stage_incoming_hit(
    state: &PlayerSpellState,
    magnitude: u32,
    now: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
    ),
    SpellCastDisposition,
> {
    stage_hit(
        state,
        magnitude,
        now,
        true,
        false,
        None,
        HitDelivery::Ordinary,
    )
}

/// CONDITIONS-0 §3.5: an `agony` tick skips the whole incoming mitigation pipeline (damage
/// reduction and the mana shield included, §3.3); only the D54 HP floor and the lifecycle of
/// [`stage_creature_hit`] apply.
pub fn stage_agony_hit(
    state: &PlayerSpellState,
    magnitude: u32,
    now: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
    ),
    SpellCastDisposition,
> {
    stage_hit(
        state,
        magnitude,
        now,
        false,
        false,
        None,
        HitDelivery::Ordinary,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitDelivery {
    Ordinary,
    Reflected,
    DirectHealth,
    Undefined,
}

/// Pinned Soul War Lua `Creature:addHealth(-amount)` bypasses combatBlockHit
/// and origin reductions, while Game::combatChangeHealth keeps mana shield and
/// the canonical lethal-health pipeline. The dispatch caller qualifies source.
pub fn stage_soul_war_lua_health_loss(
    state: &PlayerSpellState,
    magnitude: u32,
    now: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
    ),
    SpellCastDisposition,
> {
    stage_hit(
        state,
        magnitude,
        now,
        false,
        false,
        None,
        HitDelivery::DirectHealth,
    )
}

/// Crystal eventcallback_on_combat_taint.lua:114-120 samples both resources
/// before the health call can consume shield mana. Lua addMana(-n,false) then
/// changes mana directly, including after the queued lethal-health transition.
pub fn stage_soul_war_fifth_taint(
    state: &PlayerSpellState,
    now: u64,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
    ),
    SpellCastDisposition,
> {
    let hp_loss = state.health.div_ceil(10);
    let mana_loss = state.mana.div_ceil(10);
    let (mut next, damage) = stage_soul_war_lua_health_loss(state, hp_loss, now)?;
    // Lua changeMana clamps MP only; it does not run combat shield cleanup.
    next.mana = next.mana.saturating_sub(mana_loss);
    // stage_hit already published exactly one resource/condition revision.
    // A positive pre-hit HP value always changes HP, shield, or Gift state.
    Ok((next, damage))
}

fn stage_hit(
    state: &PlayerSpellState,
    magnitude: u32,
    now: u64,
    mitigated: bool,
    preprocessed: bool,
    components: Option<(u32, u32)>,
    delivery: HitDelivery,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
    ),
    SpellCastDisposition,
> {
    stage_hit_with_gate(
        state,
        magnitude,
        now,
        mitigated,
        preprocessed,
        components,
        delivery,
    )
    .map(|(next, damage, _)| (next, damage))
}

struct HitBreakdown {
    hit_gate: u32,
    primary_applied: u32,
}

#[allow(clippy::too_many_arguments)]
fn stage_hit_with_gate(
    state: &PlayerSpellState,
    magnitude: u32,
    now: u64,
    mitigated: bool,
    preprocessed: bool,
    components: Option<(u32, u32)>,
    delivery: HitDelivery,
) -> Result<
    (
        PlayerSpellState,
        crate::ability::creature_bite::FlooredDamage,
        HitBreakdown,
    ),
    SpellCastDisposition,
> {
    use oteryn_gameplay_domain::domain::condition::ConflictKey;
    if !state.conditions.accepts_time(now)
        || state.health == 0
        || state.health > state.facts.max_health
        || state.mana > state.facts.max_mana
    {
        return rejected();
    }
    let mut next = state.clone();
    let direct_health = delivery == HitDelivery::DirectHealth;
    let mut remaining = magnitude;
    let mut primary_remaining = components.map_or(0, |(primary, _)| primary);
    if mitigated
        && !preprocessed
        && let Some(attributes) = next.conditions.active_at(ConflictKey::Attributes, now)
        && let ConditionValues::Attributes {
            incoming_reduction_percent,
            ..
        } = attributes.definition().values()
    {
        if magnitude > i32::MAX as u32 || incoming_reduction_percent > 100 {
            return rejected();
        }
        // Pinned Avatar removes ceil(hit * percent / 100), then retains the remainder.
        let removed = (u64::from(magnitude) * u64::from(incoming_reduction_percent)).div_ceil(100);
        remaining = magnitude
            .checked_sub(u32::try_from(removed).map_err(|_| SpellCastDisposition::Rejected)?)
            .ok_or(SpellCastDisposition::Rejected)?;
    }
    if mitigated && delivery != HitDelivery::Reflected {
        // Crystal game.cpp:8045-8060 truncates Combat Mastery and Virtue independently
        // for each component, before the single shield/health/Gift occurrence.
        let reduction = state.virtue_party_bonuses(now).damage_reduction.min(100);
        let reduce = |value| {
            let value = state.combat_mastery_damage_reduction(value, now);
            (u64::from(value) * u64::from(100 - reduction) / 100) as u32
        };
        remaining = if let Some((primary, secondary)) = components {
            primary_remaining = reduce(primary);
            primary_remaining
                .checked_add(reduce(secondary))
                .ok_or(SpellCastDisposition::Rejected)?
        } else {
            reduce(remaining)
        };
    }
    if mitigated {
        if components.is_some() {
            primary_remaining = state
                .after_drome_incoming_bonus(primary_remaining, now)
                .ok_or(SpellCastDisposition::Rejected)?;
        }
        // Manual combat.md:276-278: only a live Drome status amplifies incoming
        // combat damage. Arena CURRENT-HP effects use their direct successor.
        remaining = state
            .after_drome_incoming_bonus(remaining, now)
            .ok_or(SpellCastDisposition::Rejected)?;
    }
    let hit_gate = remaining;
    // Crystal src/game/game.cpp:8004-8066 skips origin-based reductions for Lua addHealth,
    // but :8142-8155 and :8290 retain mana shields and the existing lethal-health owner.
    // Crystal 201189f src/game/game.cpp:8142 excludes Undefined only from mana
    // shield, while creature.cpp:842-845 retains baseline mitigation and the
    // normal HP owner below retains reductions, Gift and the lethal lifecycle.
    let mut shield_mana_spent = 0;
    if (mitigated || direct_health) && delivery != HitDelivery::Undefined {
        let capacity = next
            .conditions
            .mana_shield_at(now)
            .filter(|capacity| *capacity > 0);
        let (absorbed, mana_spent) =
            oteryn_gameplay_domain::domain::mana_shield::absorb_mana_shield(
                remaining,
                next.mana,
                capacity,
                next.equipped_mana_shield,
            );
        if absorbed > 0 {
            if let Some(capacity) = capacity {
                next.conditions
                    .consume_mana_shield(now, capacity, absorbed)
                    .map_err(|_| SpellCastDisposition::Rejected)?;
            }
            next.mana -= mana_spent;
            shield_mana_spent = mana_spent;
            remaining -= absorbed;
            primary_remaining = primary_remaining.saturating_sub(absorbed);
        }
        // NULL-caster Lua health removes the condition only after a real
        // nonzero mana-damage pass (Crystal game.cpp:8159-8178).
        if next.mana == 0 && (!direct_health || mana_spent > 0) {
            next.conditions.remove_type(ConditionType::ManaShield);
        }
    }
    if mitigated || direct_health {
        next.apply_wheel_gift(remaining, now)?;
    }
    let mut damage = crate::ability::creature_bite::floor_creature_damage(next.health, remaining);
    damage.shield_mana_spent = shield_mana_spent;
    next.health = damage.health_after;
    next.recent_damage
        .record(now, damage.applied.saturating_add(shield_mana_spent));
    if next.health == 0 {
        next.clear_wheel_gift_battle(now);
        clear_on_lifecycle(&mut next);
    }
    if next != *state {
        next.advance_batch_revision()?;
    }
    Ok((
        next,
        damage,
        HitBreakdown {
            hit_gate,
            primary_applied: primary_remaining.min(damage.applied),
        },
    ))
}

#[cfg(test)]
mod energy_ring_tests;
#[cfg(test)]
mod srvgap_c4_tests;

#[cfg(test)]
mod tests {
    #![allow(clippy::items_after_test_module)]
    #![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
    use super::super::Vocation;
    use super::super::cast::CharacterCastFacts;
    use super::super::combat_batch::{AvatarState, ManaShieldState};
    use super::*;
    fn actor() -> PlayerSpellState {
        PlayerSpellState::new(
            CharacterCastFacts {
                vocation: Vocation::Knight,
                level: 100,
                magic_level: 10,
                max_health: 1000,
                max_mana: 500,
                max_soul: 100,
            },
            0,
            0,
        )
        .unwrap()
    }
    #[test]
    fn srx3_soul_war_lua_health_loss_skips_avatar_but_keeps_mana_shield() {
        let mut state = actor();
        apply_combat_change(
            &mut state,
            &OwnerCombatChange::Avatar(AvatarState {
                expires_ms: 15000,
                outfit_look_type: 1590,
                incoming_reduction_percent: 80,
                critical_chance_percent: 100,
                critical_extra_percentage_points: 15,
            }),
            0,
        )
        .unwrap();
        apply_combat_change(
            &mut state,
            &OwnerCombatChange::ManaShield(ManaShieldState {
                capacity: 300,
                expires_ms: 2000,
            }),
            0,
        )
        .unwrap();
        let before = state.clone();
        let (next, hit) = stage_soul_war_lua_health_loss(&state, 500, 1_000_000).unwrap();
        assert_eq!(next.vitals().health, 800);
        assert_eq!(next.vitals().mana, 200);
        assert_eq!(hit.health_after, 800);
        assert_eq!(next.conditions.mana_shield_at(1_000_000), None);
        assert_eq!(
            state, before,
            "staging must not publish a partial HP/shield write"
        );
    }

    #[test]
    fn srx3_soul_war_fifth_taint_samples_mana_before_health_shield_in_one_batch() {
        let mut state = actor();
        state.facts.max_mana = 1000;
        state.mana = 1000;
        apply_combat_change(
            &mut state,
            &OwnerCombatChange::ManaShield(ManaShieldState {
                capacity: 1000,
                expires_ms: 2000,
            }),
            0,
        )
        .unwrap();
        let before = state.clone();
        let (next, hit) = stage_soul_war_fifth_taint(&state, 1_000_000).unwrap();
        assert_eq!(
            (next.vitals().health, next.vitals().mana),
            (1000, 800),
            "both source losses sample before shield spends mana"
        );
        assert_eq!(hit.health_after, 1000);
        assert_eq!(
            next.revision,
            before.revision + 1,
            "health, shield and direct mana form one successor"
        );
        assert_eq!(
            state, before,
            "preparation publishes no partial resource write"
        );
    }
    #[test]
    fn srx3_soul_war_fifth_taint_direct_mana_zero_does_not_remove_remaining_shield() {
        let mut state = actor();
        state.facts.max_mana = 1000;
        state.mana = 1000;
        apply_combat_change(
            &mut state,
            &OwnerCombatChange::ManaShield(ManaShieldState {
                capacity: 1000,
                expires_ms: 2000,
            }),
            0,
        )
        .unwrap();
        // Model an earlier direct resource drain after the legal shield grant.
        state.mana = 110;
        let (next, _) = stage_soul_war_fifth_taint(&state, 1_000_000).unwrap();
        assert_eq!((next.vitals().health, next.vitals().mana), (1000, 0));
        assert_eq!(
            next.conditions.mana_shield_at(1_000_000),
            Some(900),
            "Lua changeMana only clamps resource, unlike health-shield processing"
        );
    }

    #[test]
    fn srx3_soul_war_fifth_taint_zero_mana_health_pass_keeps_unspent_buffer() {
        let mut state = actor();
        state.facts.max_mana = 1000;
        state.mana = 1000;
        apply_combat_change(
            &mut state,
            &OwnerCombatChange::ManaShield(ManaShieldState {
                capacity: 1000,
                expires_ms: 2000,
            }),
            0,
        )
        .unwrap();
        // Model an earlier direct resource drain after the legal shield grant.
        state.mana = 0;
        let (next, _) = stage_soul_war_fifth_taint(&state, 1_000_000).unwrap();
        assert_eq!((next.vitals().health, next.vitals().mana), (900, 0));
        assert_eq!(
            next.conditions.mana_shield_at(1_000_000),
            Some(1000),
            "Game8178 removes shield only inside nonzero manaDamage branch"
        );
    }

    #[test]
    fn srx3_soul_war_fifth_taint_keeps_direct_mana_loss_after_queued_lethal_health() {
        let mut state = actor();
        state.health = 1;
        state.mana = 101;
        let (next, hit) = stage_soul_war_fifth_taint(&state, 1_000_000).unwrap();
        assert_eq!(
            (hit.health_after, next.vitals().health, next.vitals().mana),
            (0, 0, 90)
        );
    }

    #[test]
    fn news_8933_death_keeps_every_standard_stance_and_its_durable_key() {
        use oteryn_gameplay_spell_rules::native_actor_states::StandardStance;
        for stance in [
            StandardStance::BloodRage,
            StandardStance::Protector,
            StandardStance::Sharpshooter,
            StandardStance::Harmony,
            StandardStance::Justice,
            StandardStance::Sustain,
        ] {
            let mut state = actor();
            state.stance = Some(stance);
            state.stance_key = Some(stance.key().into());
            clear_on_lifecycle(&mut state);
            assert_eq!(state.standard_stance(), Some(stance));
            assert_eq!(state.durable_stance_key(), Some(stance.key()));
        }
    }

    #[test]
    fn cancel_mana_shield_requires_active_capacity_and_removes_it() {
        let mut state = actor();
        apply_combat_change(
            &mut state,
            &OwnerCombatChange::ManaShield(ManaShieldState {
                capacity: 300,
                expires_ms: 2000,
            }),
            0,
        )
        .unwrap();
        let vitals = (state.health, state.mana, state.soul, state.revision);
        assert_eq!(
            remove_condition_at(&mut state, "manashield", 1_000_000),
            Ok(true)
        );
        assert_eq!(state.conditions.mana_shield_at(1_000_000), None);
        assert_eq!(
            (state.health, state.mana, state.soul, state.revision),
            vitals
        );
        let before = state.clone();
        assert_eq!(
            remove_condition_at(&mut state, "manashield", 1_000_000),
            Err(SpellCastDisposition::TargetIllegal)
        );
        assert_eq!(state, before);
    }

    #[test]
    fn cancel_mana_shield_refuses_absent_expired_and_depleted_without_mutation() {
        for scenario in 0..3 {
            let mut state = actor();
            if scenario != 0 {
                apply_combat_change(
                    &mut state,
                    &OwnerCombatChange::ManaShield(ManaShieldState {
                        capacity: 300,
                        expires_ms: 2000,
                    }),
                    0,
                )
                .unwrap();
            }
            if scenario == 2 {
                apply_combat_change(
                    &mut state,
                    &OwnerCombatChange::ConsumeManaShield {
                        expected_capacity: 300,
                        amount: 300,
                    },
                    1000,
                )
                .unwrap();
            }
            let before = state.clone();
            let now = if scenario == 1 { 2_000_000 } else { 1_000_000 };
            assert_eq!(
                remove_condition_at(&mut state, "manashield", now),
                Err(SpellCastDisposition::TargetIllegal)
            );
            assert_eq!(state, before);
        }
    }

    #[test]
    fn cancel_magic_shield_cast_guard_is_atomic_with_payment_and_revision() {
        use super::super::cast::{CastContext, cast, v1_spell_book};
        use super::super::{Execution, ManaCost, SpellBook, SpellEffect};
        use crate::ability::{AbilityOccurrence, RevisionSet};
        use oteryn_protocol_oteryn::actor_spell::{SpellCastIntent, SpellTarget};
        use oteryn_simulation_determinism::SemanticTimeMicros;
        use std::num::NonZeroU32;
        let mut spell = v1_spell_book()
            .unwrap()
            .indexed(NonZeroU32::new(1).unwrap())
            .unwrap()
            .clone();
        // Header-isolated actor test: preserve the real cast/condition/payment
        // path while source entitlement and content binding qualify separately.
        spell.authored = None;
        spell.vocations = std::collections::BTreeSet::from([Vocation::Knight]);
        spell.premium = false;
        spell.learning_required = false;
        spell.needs_target = false;
        spell.target_or_direction = false;
        spell.self_target = true;
        spell.mana = ManaCost::Fixed(17);
        spell.soul = 3;
        spell.execution = Execution::Effects(vec![SpellEffect::RemoveCondition {
            condition: "manashield".into(),
        }]);
        let book = SpellBook::new(vec![spell]).unwrap();
        let intent = SpellCastIntent {
            spell: NonZeroU32::new(1).unwrap(),
            target: SpellTarget::None,
            aim_at_target: false,
        };
        for scenario in 0..4 {
            let mut state = actor();
            if scenario != 0 {
                apply_combat_change(
                    &mut state,
                    &OwnerCombatChange::ManaShield(ManaShieldState {
                        capacity: 300,
                        expires_ms: 2000,
                    }),
                    0,
                )
                .unwrap();
            }
            if scenario == 2 {
                apply_combat_change(
                    &mut state,
                    &OwnerCombatChange::ConsumeManaShield {
                        expected_capacity: 300,
                        amount: 300,
                    },
                    1000,
                )
                .unwrap();
            }
            let before = state.clone();
            let micros = if scenario == 1 { 2_000_000 } else { 1_000_000 };
            let result = cast(
                &book,
                &state,
                &intent,
                CastContext {
                    caster: "actor:cms-test",
                    owner_scope: "channel:cms-test",
                    occurrence: AbilityOccurrence::new(
                        "cms-test",
                        RevisionSet::new("r", "c", "w", "f", "s").unwrap(),
                    )
                    .unwrap(),
                    now: SemanticTimeMicros::from_micros(micros),
                    draw: &mut |_, _| panic!("Cancel Magic Shield has no random roll"),
                },
            );
            assert_eq!(state, before);
            if scenario != 3 {
                assert_eq!(result, Err(SpellCastDisposition::TargetIllegal));
            } else {
                let next = result.unwrap();
                assert_eq!(next.conditions.mana_shield_at(micros), None);
                assert_eq!(
                    (next.health, next.mana, next.soul, next.revision),
                    (
                        state.health,
                        state.mana - 17,
                        state.soul - 3,
                        state.revision + 1
                    )
                );
                assert_ne!(next.cooldowns, state.cooldowns);
            }
        }
    }

    #[test]
    fn all_qualified_catalog_condition_shapes_convert_to_actual_store_definitions() {
        let catalog: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../tools/content-schema/spell-authoring/samples/executable-spell-catalog.json"
        ))
        .unwrap();
        let mut checked = 0;
        for bundle in catalog["bundles"].as_array().unwrap() {
            let dependencies: crate::spell::executable_catalog::DependencyProfile =
                serde_json::from_value(bundle["dependencies"].clone()).unwrap();
            for effect in &dependencies.effects {
                if effect.condition.is_some() {
                    assert!(
                        condition_definition(effect, &dependencies).is_ok(),
                        "{}",
                        effect.identity.key
                    );
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 19);
    }
    #[test]
    fn enchant_live_modifier_expires_without_rewriting_base_magic_or_training() {
        let mut state = actor();
        let build = crate::durability::character_build::DurableBuildState::new(
            "knight",
            (10, 123),
            [(50, 456); 7],
        )
        .unwrap();
        state.training =
            Some(super::super::mana_training::LiveManaTraining::from_owned_build(&build));
        let original_facts = state.character_facts();
        let original_training = state.training.clone();
        let profile:EffectProfile=serde_json::from_value(serde_json::json!({"identity":{"key":"candidate:spell/enchant_party/effect-attributes","revision":"spell-p2-r20"},"operation":"condition","duration_ms":120000,"condition":{"type":"attributes","lifetime":"fixed_duration","buff_spell":true,"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"add","value":1}]}})).unwrap();
        apply_effect(&mut state, &profile, 0).unwrap();
        assert_eq!(state.owned_effective_magic_level(119999000), Ok(11));
        assert_eq!(state.owned_effective_magic_level(120000000), Ok(10));
        assert_eq!(state.character_facts(), original_facts);
        assert_eq!(state.training, original_training);
        let mut ambiguous = profile.clone();
        ambiguous.identity.key = "candidate:spell/unqualified/effect-attributes".into();
        let before = state.clone();
        assert_eq!(
            apply_effect(&mut state, &ambiguous, 0),
            Err(SpellCastDisposition::Rejected)
        );
        assert_eq!(state, before);
    }
    #[test]
    fn shield_actual_store_and_correlated_mana_are_one_staged_write() {
        let mut state = actor();
        apply_combat_change(
            &mut state,
            &OwnerCombatChange::ManaShield(ManaShieldState {
                capacity: 300,
                expires_ms: 2000,
            }),
            0,
        )
        .unwrap();
        let before = state.clone();
        assert_eq!(
            apply_combat_change(
                &mut state,
                &OwnerCombatChange::ConsumeManaShield {
                    expected_capacity: 299,
                    amount: 50
                },
                1000
            ),
            Err(SpellCastDisposition::Rejected)
        );
        assert_eq!(state, before);
        apply_combat_change(
            &mut state,
            &OwnerCombatChange::ConsumeManaShield {
                expected_capacity: 300,
                amount: 50,
            },
            1000,
        )
        .unwrap();
        assert_eq!(state.mana, 450);
        assert_eq!(state.conditions.mana_shield_at(1000000), Some(250));
        assert_eq!(state.conditions.mana_shield_at(2000000), None);
        assert_eq!(state.revision, before.revision);
    }
    #[test]
    fn light_reads_real_level_color_and_linear_expiry_without_draining_ticks() {
        let mut state = actor();
        apply_definition(
            &mut state,
            definition(
                "spell.light",
                ConditionValues::SpellLight {
                    level: 6,
                    color: 215,
                    duration_ms: 60000,
                },
            )
            .unwrap(),
            0,
            0,
        )
        .unwrap();
        assert_eq!(state.conditions.light_at(0), Some((6, Some(215))));
        assert_eq!(state.conditions.light_at(10000000), Some((5, Some(215))));
        assert_eq!(state.conditions.light_at(59999999), Some((1, Some(215))));
        assert_eq!(state.conditions.light_at(60000000), None);
        let before = state.clone();
        assert!(
            apply_combat_change(
                &mut state,
                &OwnerCombatChange::ManaShield(ManaShieldState {
                    capacity: 0,
                    expires_ms: 1000
                }),
                0
            )
            .is_err()
        );
        assert_eq!(state, before);
    }
    #[test]
    fn avatar_outfit_and_attributes_expire_and_swift_does_not_erase_outfit() {
        let mut state = actor();
        apply_combat_change(
            &mut state,
            &OwnerCombatChange::Avatar(AvatarState {
                expires_ms: 15000,
                outfit_look_type: 1590,
                incoming_reduction_percent: 80,
                critical_chance_percent: 100,
                critical_extra_percentage_points: 15,
            }),
            0,
        )
        .unwrap();
        assert_eq!(state.conditions.outfit_at(14999999), Some(1590));
        assert!(state.conditions.attributes_at(15000000).is_none());
        assert!(state.conditions.outfit_at(15000000).is_none());
        apply_definition(
            &mut state,
            definition(
                "spell.swift.attributes",
                ConditionValues::Attributes {
                    duration_ms: 10000,
                    critical_chance_percent: 0,
                    critical_extra_percentage_points: 0,
                    damage_dealt_percent: 70,
                    incoming_reduction_percent: 0,
                },
            )
            .unwrap(),
            6000,
            0,
        )
        .unwrap();
        assert_eq!(state.conditions.outfit_at(14000000), Some(1590));
        assert!(matches!(
            state.conditions.attributes_at(14000000),
            Some(ConditionValues::Attributes {
                damage_dealt_percent: 70,
                critical_chance_percent: 0,
                ..
            })
        ));
    }
    #[test]
    fn real_regeneration_dual_clocks_pz_suppression_and_bounded_catchup() {
        let mut state = actor();
        state.health = 100;
        state.mana = 100;
        apply_definition(
            &mut state,
            definition(
                "spell.recovery",
                ConditionValues::SpellRegeneration {
                    sub_id: 0,
                    duration_ms: 10000,
                    health_gain: 20,
                    health_interval_ms: 3000,
                    mana_gain: 7,
                    mana_interval_ms: 2000,
                },
            )
            .unwrap(),
            0,
            0,
        )
        .unwrap();
        assert!(
            tick(&mut state, 3000, TickFacts::default())
                .unwrap()
                .is_empty()
        );
        assert_eq!((state.health, state.mana), (120, 107));
        tick(
            &mut state,
            6000,
            TickFacts {
                in_protection_zone: true,
                standing_on_field: None,
            },
        )
        .unwrap();
        assert_eq!((state.health, state.mana), (120, 107));
        tick(&mut state, 10000, TickFacts::default()).unwrap();
        // Crystal201189f src/creatures/combat/condition.cpp:1348-1356,1385-1391:
        // leaving PZ permits one pulse and resets each accumulator to zero;
        // suppressed mana time never grants multiple retrospective pulses.
        assert_eq!((state.health, state.mana), (140, 114));
        assert!(state.conditions.instances().is_empty());
        let revision = state.revision;
        clear_on_lifecycle(&mut state);
        assert_eq!(state.revision, revision);
    }
}

pub fn movement_speed(state: &PlayerSpellState, now: u64, equipment_delta: i32) -> u16 {
    movement_speed_with(state, now, 0, i64::from(equipment_delta))
}
/// SPEED-1 effective speed (CONDITIONS-0 §4.1): the base speed, the spell conditions' `SPEED`
/// delta plus `other_delta` (the runtime condition owner's), and the equipment speed.
pub fn movement_speed_with(
    state: &PlayerSpellState,
    now: u64,
    other_delta: i64,
    equipment_speed: i64,
) -> u16 {
    let live_speed = state
        .timed_equipment_values()
        .map_or(state.imbuement_speed, |values| values.speed);
    movement_speed_with_worn_equipment(
        state,
        now,
        other_delta,
        equipment_speed.saturating_add(i64::from(live_speed)),
    )
}

/// Use the full speed of the qualified worn read, which already includes
/// available imbuements.
pub fn movement_speed_with_worn_equipment(
    state: &PlayerSpellState,
    now: u64,
    other_delta: i64,
    equipment_speed: i64,
) -> u16 {
    crate::movement::speed::effective_speed(
        i64::from(state.base_speed),
        state
            .conditions
            .speed_delta_at(now)
            .saturating_add(other_delta),
        equipment_speed,
    )
}

/// The actual actor owner must lower every combat tick before installing this
/// complete successor. The struct itself grants no periodic damage authority.
pub struct ConditionCycle {
    pub next: PlayerSpellState,
    pub combat_ticks: Vec<ConditionTick<String>>,
    pub publish_vitals: bool,
}
pub fn stage_owner_cycle(
    state: &PlayerSpellState,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
    facts: Option<TickFacts>,
) -> Result<Option<ConditionCycle>, SpellCastDisposition> {
    stage_cycle(state, now, facts, true, true, None)
}
pub fn stage_owner_cycle_without_damage(
    state: &PlayerSpellState,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
    facts: TickFacts,
) -> Result<Option<ConditionCycle>, SpellCastDisposition> {
    stage_cycle(state, now, Some(facts), false, true, None)
}
/// Source candidates require a genuine current party/no-party owner. Unknown
/// party facts skip Serene evaluation; they never manufacture SoloParty.
pub fn stage_source_owner_cycle(
    state: &PlayerSpellState,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
    facts: Option<TickFacts>,
    world: Option<&dyn super::harmony::SereneWorld>,
) -> Result<Option<ConditionCycle>, SpellCastDisposition> {
    stage_cycle(state, now, facts, true, false, world)
}
pub fn stage_source_owner_cycle_without_damage(
    state: &PlayerSpellState,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
    facts: TickFacts,
    world: Option<&dyn super::harmony::SereneWorld>,
) -> Result<Option<ConditionCycle>, SpellCastDisposition> {
    stage_cycle(state, now, Some(facts), false, false, world)
}
fn stage_cycle(
    state: &PlayerSpellState,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
    facts: Option<TickFacts>,
    damage: bool,
    legacy_solo: bool,
    world: Option<&dyn super::harmony::SereneWorld>,
) -> Result<Option<ConditionCycle>, SpellCastDisposition> {
    let mut next = state.clone();
    next.credit_soul_window(now.get(), facts.map(|facts| facts.in_protection_zone));
    if let Some(world) = world {
        next.tick_with_world(now, world)
            .map_err(|_| SpellCastDisposition::Rejected)?;
    } else if legacy_solo {
        next.tick(now).map_err(|_| SpellCastDisposition::Rejected)?;
    }
    let combat_ticks = if let Some(facts) = facts {
        tick_inner(&mut next, now.get(), facts, damage)?
    } else {
        next.conditions
            .expire_non_ticking_checked(now.get())
            .map_err(|_| SpellCastDisposition::Rejected)?;
        Vec::new()
    };
    if &next == state && combat_ticks.is_empty() {
        return Ok(None);
    }
    let publish_vitals = next.vitals() != state.vitals()
        || next.conditions.instances() != state.conditions.instances();
    next.revision = if publish_vitals {
        state
            .revision
            .checked_add(1)
            .ok_or(SpellCastDisposition::Rejected)?
    } else {
        state.revision
    };
    Ok(Some(ConditionCycle {
        next,
        combat_ticks,
        publish_vitals,
    }))
}

/// A qualified source presentation operation carries no actor mutation. Its
/// complete cue is still staged by the actual presentation owner before payment.
pub fn is_presentation_only(profile: &EffectProfile) -> bool {
    profile.operation == "presentation_only"
        && profile.presentation.is_some()
        && profile.damage_type.is_none()
        && profile.formula.is_none()
        && profile.condition.is_none()
        && profile.mitigated_by.is_none()
        && profile.removed_condition.is_none()
        && profile.duration_ms.is_none()
        && profile.created_item.is_none()
        && profile.pvp_safe_item.is_none()
        && profile.duration_range_ms.is_none()
        && profile.duration_selection.is_none()
        && profile.safe_world_type.is_none()
        && profile.refuse_on.is_none()
        && profile.description_template.is_none()
}

impl PlayerSpellState {
    /// Replace the contribution from a current, fenced worn equipment snapshot.
    pub fn install_equipped_imbuement_bonuses(&mut self, skills: [u32; 8], speed: i32) {
        self.imbuement_skills = skills;
        self.imbuement_speed = speed;
    }

    pub fn owned_skill_adjustments(
        &self,
        now_us: u64,
    ) -> Result<OwnedSkillAdjustments, SpellCastDisposition> {
        let native = self
            .conditions
            .skill_adjustments(now_us)
            .ok_or(SpellCastDisposition::Rejected)?;
        let wheel = self.wheel_effects_at(now_us);
        Ok(OwnedSkillAdjustments {
            imbuement_skills: self
                .timed_equipment_values()
                .map_or(self.imbuement_skills, |values| values.skills),
            wheel_skills: std::array::from_fn(|index| {
                wheel.map_or(0, |effects| effects.skill_bonus(index))
            }),
            wheel_magic: wheel.map_or(0, |effects| effects.magic_skill_bonus()),
            native,
            source: self.conditions.effective_attributes(now_us),
            justice_percent: if self.stance
                == Some(oteryn_gameplay_spell_rules::native_actor_states::StandardStance::Justice)
            {
                if self
                    .monk
                    .as_ref()
                    .is_some_and(super::harmony::MonkState::serene)
                {
                    16
                } else {
                    8
                }
            } else {
                0
            },
        })
    }
    /// Current seven skills from the already loaded durable build and live conditions.
    /// Missing build data never falls back to the creation-time starting skill.
    pub fn owned_effective_skills(
        &self,
        build: &crate::durability::character_build::DurableBuildState,
        now_us: u64,
    ) -> Result<[u32; 7], SpellCastDisposition> {
        let base = build.skills().map(|(level, _)| level);
        if self.owned_skills != Some(base)
            || super::Vocation::from_key(build.vocation()) != Some(self.facts.vocation)
            || u32::from(build.magic().0) != self.facts.magic_level
        {
            return rejected();
        }
        let adjustments = self.owned_skill_adjustments(now_us)?;
        let mut effective = [0; 7];
        for (index, level) in base.into_iter().enumerate() {
            effective[index] = adjustments
                .adjust_skill(u32::from(level), index)
                .ok_or(SpellCastDisposition::Rejected)?;
        }
        Ok(effective)
    }
    pub fn owned_effective_magic_level(&self, now_us: u64) -> Result<u32, SpellCastDisposition> {
        self.owned_skill_adjustments(now_us)?
            .adjust_magic_level(self.character_facts().magic_level)
            .ok_or(SpellCastDisposition::Rejected)
    }
    pub fn owned_invisible_at(&self, now_us: u64) -> Result<bool, SpellCastDisposition> {
        if !self.conditions.accepts_time(now_us) {
            return rejected();
        }
        Ok(self.equipped_invisible(now_us) || self.conditions.invisible_at(now_us))
    }
}

/// Current read projection of existing stored modifiers; no base Character mutation.
/// Every percent delta is computed from the independently provided immutable base.
#[derive(Debug, Clone, Copy)]
pub struct OwnedSkillAdjustments {
    imbuement_skills: [u32; 8],
    wheel_skills: [u32; 7],
    wheel_magic: u32,
    native: oteryn_gameplay_foundation::foundation::condition::SkillAdjustments,
    justice_percent: u32,
    source: oteryn_gameplay_domain::domain::condition::attributes::AttributeModifiers,
}
impl OwnedSkillAdjustments {
    /// Casts replace the actor cache with their same-transaction Wheel/Atelier projection.
    pub fn with_wheel(
        mut self,
        wheel: Option<&oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects>,
    ) -> Self {
        self.wheel_skills =
            std::array::from_fn(|index| wheel.map_or(0, |effects| effects.skill_bonus(index)));
        self.wheel_magic = wheel.map_or(0, |effects| effects.magic_skill_bonus());
        self
    }

    fn adjust(
        loyalty_level: u32,
        trained_level: u32,
        native: i32,
        imbuement: u32,
        modifier: Option<oteryn_gameplay_domain::domain::condition::attributes::AttributeModifier>,
    ) -> Option<u32> {
        use oteryn_gameplay_domain::domain::condition::attributes::AttributeModifier;
        let source = match modifier {
            None | Some(AttributeModifier::PercentOfBase(0)) => 0,
            Some(AttributeModifier::Add(delta)) => i128::from(delta),
            Some(AttributeModifier::PercentOfBase(percent)) => {
                if !(1..=100).contains(&percent) {
                    return None;
                }
                i128::from(trained_level) * (i128::from(percent) - 100) / 100
            }
        };
        u32::try_from(
            (i128::from(loyalty_level) + i128::from(native) + i128::from(imbuement) + source)
                .max(0),
        )
        .ok()
    }
    pub fn adjust_magic_level(self, base: u32) -> Option<u32> {
        self.adjust_projected_magic_level(base, base)
    }

    /// Apply the condition delta from trained magic to the loyalty-adjusted level.
    pub fn adjust_projected_magic_level(
        self,
        loyalty_level: u32,
        trained_level: u32,
    ) -> Option<u32> {
        Self::adjust(
            loyalty_level,
            trained_level,
            self.native.magic_level,
            self.imbuement_skills[7],
            self.source.magic_points,
        )?
        .checked_add(self.wheel_magic)
    }
    pub fn adjust_shielding(self, base: u32) -> Option<u32> {
        self.adjust_skill(base, 5)
    }
    pub fn adjust_skill(self, base: u32, index: usize) -> Option<u32> {
        self.adjust_projected_skill(base, base, index)
    }

    /// Apply condition and stance deltas from the trained skill to the loyalty-adjusted level.
    pub fn adjust_projected_skill(
        self,
        loyalty_level: u32,
        trained_level: u32,
        index: usize,
    ) -> Option<u32> {
        let (native, modifier) = match index {
            0 => (self.native.fist, None),
            1..=3 => (self.native.melee, self.source.melee),
            4 => (self.native.distance, self.source.distance),
            5 => (self.native.shielding, self.source.shielding),
            6 => (0, self.source.fishing),
            _ => return None,
        };
        let imbuement = self.imbuement_skills[index];
        let value = Self::adjust(loyalty_level, trained_level, native, imbuement, modifier)?
            .checked_add(self.wheel_skills[index])?;
        if index == 0 {
            value.checked_add(trained_level.checked_mul(self.justice_percent)? / 100)
        } else {
            Some(value)
        }
    }
}

#[cfg(test)]
mod source_attribute_projection_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use oteryn_gameplay_domain::domain::condition::ConditionValues;
    use oteryn_gameplay_domain::domain::condition::attributes::AttributeModifier as M;
    use oteryn_gameplay_domain::domain::condition::attributes::AttributeModifiers;
    use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
    fn actor(magic: u32) -> PlayerSpellState {
        PlayerSpellState::new(
            super::super::cast::CharacterCastFacts {
                vocation: super::super::Vocation::Knight,
                level: 100,
                magic_level: magic,
                max_health: 1000,
                max_mana: 500,
                max_soul: 100,
            },
            0,
            0,
        )
        .unwrap()
    }
    fn apply(state: &mut PlayerSpellState, modifiers: AttributeModifiers) {
        apply_definition(
            state,
            ConditionDefinition::new(
                "source.native.attributes",
                1,
                ConditionValues::SourceAttributes {
                    modifiers,
                    duration_ms: 1000,
                },
            )
            .unwrap(),
            0,
            0,
        )
        .unwrap();
    }
    #[test]
    fn source_flat_magic_reaches_actual_cast_reader_and_exact_expiry_keeps_base() {
        let mut state = actor(10);
        let base = state.character_facts();
        apply(
            &mut state,
            AttributeModifiers {
                magic_points: Some(M::Add(-1)),
                ..Default::default()
            },
        );
        assert_eq!(state.owned_effective_magic_level(0), Ok(9));
        assert_eq!(state.owned_effective_magic_level(999_999), Ok(9));
        assert_eq!(state.owned_effective_magic_level(1_000_000), Ok(10));
        assert_eq!(state.character_facts(), base);
    }
    #[test]
    fn percent_uses_original_base_and_melee_does_not_modify_fist_shield_or_fishing() {
        let mut state = actor(53);
        apply(
            &mut state,
            AttributeModifiers {
                magic_points: Some(M::PercentOfBase(90)),
                melee: Some(M::PercentOfBase(40)),
                distance: Some(M::Add(-15)),
                ..Default::default()
            },
        );
        let read = state.owned_skill_adjustments(0).unwrap();
        assert_eq!(read.adjust_magic_level(53), Some(48));
        for index in 1..=3 {
            assert_eq!(read.adjust_skill(53, index), Some(22));
        }
        assert_eq!(read.adjust_skill(53, 4), Some(38));
        for index in [0, 5, 6] {
            assert_eq!(read.adjust_skill(53, index), Some(53));
        }
        assert_eq!(read.adjust_shielding(53), Some(53));
        assert_eq!(read.adjust_skill(53, 7), None);
    }
    #[test]
    fn shielding_combines_source_modifier_with_wheel_bonus_and_expires_source() {
        let mut state = actor(53);
        apply(
            &mut state,
            AttributeModifiers {
                shielding: Some(M::Add(7)),
                ..Default::default()
            },
        );
        let mut read = state.owned_skill_adjustments(0).unwrap();
        read.wheel_skills[5] = 3;
        assert_eq!(read.adjust_shielding(53), Some(63));
        assert_eq!(read.adjust_skill(53, 5), Some(63));
        let mut expired = state.owned_skill_adjustments(1_000_000).unwrap();
        expired.wheel_skills[5] = 3;
        assert_eq!(expired.adjust_shielding(53), Some(56));
    }

    #[test]
    fn current_skills_require_loaded_matching_build_and_apply_live_modifiers() {
        use crate::durability::character_build::DurableBuildState;
        let mut state = actor(10);
        let build = DurableBuildState::new(
            "knight".to_owned(),
            (10, 0),
            [
                (11, 0),
                (31, 0),
                (53, 0),
                (71, 0),
                (89, 0),
                (97, 0),
                (19, 0),
            ],
        )
        .unwrap();
        assert!(state.owned_effective_skills(&build, 0).is_err());
        state.load_owned_build(&build).unwrap();
        apply(
            &mut state,
            AttributeModifiers {
                melee: Some(M::PercentOfBase(40)),
                distance: Some(M::Add(-15)),
                ..Default::default()
            },
        );
        assert_eq!(
            state.owned_effective_skills(&build, 0),
            Ok([11, 13, 22, 29, 74, 97, 19])
        );
        // Expiry is exact even before the condition cleanup pass.
        assert_eq!(
            state.owned_effective_skills(&build, 1_000_000),
            Ok([11, 31, 53, 71, 89, 97, 19])
        );
        let mut changed = build.skills();
        changed[2].0 += 1;
        let changed = DurableBuildState::new("knight".to_owned(), (10, 0), changed).unwrap();
        assert!(state.owned_effective_skills(&changed, 0).is_err());
        let changed_magic =
            DurableBuildState::new("knight".to_owned(), (11, 0), build.skills()).unwrap();
        assert!(state.owned_effective_skills(&changed_magic, 0).is_err());
    }

    #[test]
    fn composed_deltas_clamp_once_and_overflow_or_clock_regression_refuse() {
        let mut state = actor(10);
        apply(
            &mut state,
            AttributeModifiers {
                magic_points: Some(M::Add(-20)),
                ..Default::default()
            },
        );
        apply_definition(
            &mut state,
            ConditionDefinition::new(
                "native.skills",
                1,
                ConditionValues::SpellSkills {
                    duration_ms: 1000,
                    // sub_id 1: since #2793 SpellSkills sub_id 0 shares the Crystal
                    // CONDITION_ATTRIBUTES slot and would replace the source debuff;
                    // this test composes two live modifiers.
                    sub_id: 1,
                    magic_level: 10,
                    fist: 0,
                    melee: 0,
                    distance: 0,
                    shielding: 0,
                },
            )
            .unwrap(),
            0,
            0,
        )
        .unwrap();
        assert_eq!(state.owned_effective_magic_level(0), Ok(0));
        let before = state.clone();
        assert_eq!(
            OwnedSkillAdjustments::adjust(u32::MAX, u32::MAX, 0, 0, Some(M::Add(1))),
            None
        );
        assert_eq!(
            OwnedSkillAdjustments::adjust(10, 10, 0, 0, Some(M::PercentOfBase(101))),
            None
        );
        assert_eq!(state, before);
        state.conditions.take_due(
            2000,
            oteryn_gameplay_foundation::foundation::condition::TickFacts {
                in_protection_zone: false,
                standing_on_field: None,
            },
        );
        assert!(state.owned_skill_adjustments(1999).is_err());
    }
}

#[cfg(test)]
mod agony_tests;

#[path = "actor_conditions/gourmet_food.rs"]
mod gourmet_food;
pub use gourmet_food::{gourmet_conditions, restore_gourmet_food, stage_gourmet_food};
