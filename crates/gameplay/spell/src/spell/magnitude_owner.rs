//! Qualified source-ordered magnitude finishing for the real owner batch.
//! Canary 99902524e052f37574194466c2949c576e4ab269: combat.cpp 873-878,
//! 2999-3151; creature.cpp 910-1005; monster.cpp 1415-1462;
//! game.cpp 8035-8067, 8392-8483; player.cpp 7410-7425.
//! Strict policy refuses unknown owner fields; qualified test Content may explicitly
//! omit optional numerical stages while retaining raw unknowns and real owner fences.
//! No target legality/PvP permission is granted by this numerical adapter.

use super::cast::PlayerSpellState;
use super::combat_batch::{Error, LiveActorBinding, MAX_EFFECTS};
use super::native_combat::{Element, MagnitudePlan, NativeCombatPlan};
use crate::foundation::{
    ChannelRuntimeV1, CharacterId, CompanionSnapshot, ExactActorRef, GameSessionId,
    NativeHealthChangeObservation,
};
use oteryn_gameplay_combat_rules::elite_bounty;
use oteryn_gameplay_domain::domain::condition::ConditionValues;
use oteryn_gameplay_foundation::foundation::condition::ConditionBuffDelta;

pub use oteryn_gameplay_domain::domain::magnitude_policy::MagnitudePolicy;

type EquipmentBlock<'a> = dyn FnMut(u32, crate::player_lethal::PlayerHitKind) -> Option<u32> + 'a;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExactRatio {
    pub numerator: i64,
    pub denominator: u64,
}

/// These active source systems require their own stage adapters. Empty is meaningful only
/// when every actual provider has qualified their absence; None is unknown, not empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtraStage {
    CombatCallbacks,
    ElementalImbuement,
    Charms,
    WeaponProficiency,
    Prey,
    WheelCombatMastery,
    BattleHealing,
    BlessingOfTheGrove,
    HealingLink,
    SharedConservation,
    VirtueParty,
    SustainHealing,
    SanctuaryAdjacent,
    ExposedWeakness,
    BallisticMastery,
    TargetAbsorbReflect,
    ArmorConfiguration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagnitudeOwnerBinding {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub character: CharacterId,
    pub lease_generation: u64,
    pub player_revision: u64,
    pub content_digest: [u8; 32],
}

/// Data projected by actual equipment/build/config owners under their current binding.
/// Private prepared constructors below independently bind it to the actual actor and
/// PlayerSpellState. A data snapshot alone is never a current ownership grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagnitudeOwnedAttributes {
    pub policy: MagnitudePolicy,
    pub item_augments: Vec<oteryn_gameplay_content::content::item_spell_augments::ItemSpellAugment>,
    /// Actual durable observations, retained across numerical revalidation.
    pub owner_revisions: Option<(u64, u64, Option<u64>)>,
    pub binding: MagnitudeOwnerBinding,
    pub base_critical_chance_permyriad: Option<u16>,
    pub base_critical_extra_permyriad: Option<i32>,
    pub equipment_critical_chance_permyriad: Option<u16>,
    pub equipment_critical_extra_permyriad: Option<i32>,
    pub fatal_chance_permyriad: Option<ExactRatio>,
    pub armor_penetration_permyriad: Option<u32>,
    pub elemental_pierce_permyriad: Option<Vec<(Element, u32)>>,
    /// The same fenced allocation/Atelier snapshot as owner_revisions, never an admission cache.
    pub wheel_effects: Option<oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects>,
    pub wheel_flat_damage: Option<i32>,
    pub wheel_flat_healing: Option<i32>,
    pub source_damage_multiplier_percent: Option<u32>,
    pub source_healing_multiplier_percent: Option<u32>,
    pub healing_dealt_percent: Option<u32>,
    pub monster_armor_disabled: Option<bool>,
    pub inactive_extra_stages: Option<Vec<ExtraStage>>,
}

impl MagnitudeOwnedAttributes {
    pub fn delayed_stance_snapshot(
        &self,
        resolved: super::native_delayed::Element,
        revision: u64,
        spell_id: u32,
    ) -> Result<super::native_delayed::StanceSnapshot, Error> {
        let a = self.resolved_for_policy();
        let critical_chance_permyriad = u32::from(needed(a.base_critical_chance_permyriad)?)
            .checked_add(u32::from(needed(a.equipment_critical_chance_permyriad)?))
            .ok_or(Error::InvalidMagnitude)?;
        let critical_damage_permyriad = u32::try_from(
            needed(a.base_critical_extra_permyriad)?
                .checked_add(needed(a.equipment_critical_extra_permyriad)?)
                .ok_or(Error::InvalidMagnitude)?,
        )
        .map_err(|_| Error::InvalidMagnitude)?;
        Ok(super::native_delayed::StanceSnapshot {
            intrinsic: super::native_delayed::Element::Death,
            resolved,
            state_revision: revision,
            spell_id,
            damage_multiplier_permyriad: i32::try_from(
                needed(a.source_damage_multiplier_percent)?
                    .checked_add(100)
                    .and_then(|v| v.checked_mul(100))
                    .ok_or(Error::InvalidMagnitude)?,
            )
            .map_err(|_| Error::InvalidMagnitude)?,
            critical_chance_permyriad,
            critical_damage_permyriad,
            converted: resolved != super::native_delayed::Element::Death,
        })
    }
    /// Unknown modifiers remain unknown in the owner facts. These names describe
    /// each omitted stage in the explicitly selected test baseline.
    pub fn omitted_modifiers(&self) -> Vec<&'static str> {
        let mut omitted = Vec::new();
        for (unknown, name) in [
            (
                self.base_critical_chance_permyriad.is_none(),
                "base_critical_chance",
            ),
            (
                self.base_critical_extra_permyriad.is_none(),
                "base_critical_extra",
            ),
            (
                self.equipment_critical_chance_permyriad.is_none(),
                "equipment_critical_chance",
            ),
            (
                self.equipment_critical_extra_permyriad.is_none(),
                "equipment_critical_extra",
            ),
            (self.fatal_chance_permyriad.is_none(), "fatal_chance"),
            (
                self.armor_penetration_permyriad.is_none(),
                "armor_penetration",
            ),
            (
                self.elemental_pierce_permyriad.is_none(),
                "elemental_pierce",
            ),
            (self.wheel_flat_damage.is_none(), "wheel_flat_damage"),
            (self.wheel_flat_healing.is_none(), "wheel_flat_healing"),
            (
                self.source_damage_multiplier_percent.is_none(),
                "source_damage_multiplier",
            ),
            (
                self.source_healing_multiplier_percent.is_none(),
                "source_healing_multiplier",
            ),
            (
                self.healing_dealt_percent.is_none(),
                "healing_dealt_multiplier",
            ),
            (self.monster_armor_disabled.is_none(), "armor_configuration"),
        ] {
            if unknown {
                omitted.push(name);
            }
        }
        if self.inactive_extra_stages.is_none() {
            omitted.extend([
                "combat_callbacks",
                "elemental_imbuement",
                "charms",
                "weapon_proficiency",
                "prey",
                "wheel_combat_mastery",
                "battle_healing",
                "blessing_of_the_grove",
                "healing_link",
                "shared_conservation",
                "virtue_party",
                "sustain_healing",
                "sanctuary_adjacent",
                "exposed_weakness",
                "ballistic_mastery",
                "target_absorb_reflect",
            ]);
        }
        omitted
    }

    fn resolved_for_policy(&self) -> Self {
        let mut resolved = self.clone();
        if self.policy == MagnitudePolicy::BaselineTest {
            resolved.base_critical_chance_permyriad.get_or_insert(0);
            resolved.base_critical_extra_permyriad.get_or_insert(0);
            resolved
                .equipment_critical_chance_permyriad
                .get_or_insert(0);
            resolved.equipment_critical_extra_permyriad.get_or_insert(0);
            resolved.fatal_chance_permyriad.get_or_insert(ExactRatio {
                numerator: 0,
                denominator: 1,
            });
            resolved.armor_penetration_permyriad.get_or_insert(0);
            resolved.elemental_pierce_permyriad.get_or_insert_with(|| {
                vec![
                    (Element::Physical, 0),
                    (Element::Energy, 0),
                    (Element::Fire, 0),
                    (Element::Death, 0),
                    (Element::Ice, 0),
                    (Element::Earth, 0),
                    (Element::Holy, 0),
                ]
            });
            resolved.wheel_flat_damage.get_or_insert(0);
            resolved.wheel_flat_healing.get_or_insert(0);
            resolved.source_damage_multiplier_percent.get_or_insert(0);
            resolved.source_healing_multiplier_percent.get_or_insert(0);
            resolved.healing_dealt_percent.get_or_insert(100);
            resolved.monster_armor_disabled.get_or_insert(false);
            resolved.inactive_extra_stages.get_or_insert_with(Vec::new);
        }
        resolved
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TargetOwner {
    Player(Box<PlayerSpellState>),
    Creature(Box<CompanionSnapshot>),
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    source_id: u64,
    actor: ExactActorRef,
    atom: String,
    owner: TargetOwner,
    cruelty_drain: Option<u64>,
    native_health_required: bool,
    native_health: Option<NativeHealthChangeObservation>,
}
impl Target {
    fn native_primary(&self, value: i64) -> Result<i64, Error> {
        if self.native_health_required {
            self.native_health
                .as_ref()
                .ok_or(Error::InvalidBatch)?
                .primary(value)
                .map_err(Error::Owner)
        } else {
            Ok(value)
        }
    }
}

#[derive(Debug)]
pub struct PreparedMagnitudeOwner {
    pub attributes: MagnitudeOwnedAttributes,
    resolved_attributes: MagnitudeOwnedAttributes,
    selected_item_augments:
        Vec<oteryn_gameplay_content::content::item_spell_augments::ItemSpellAugment>,
    caster: PlayerSpellState,
    selected_spell: Option<String>,
    selected_focus_group: bool,
    now_ms: u64,
    /// The physical actor condition owner is independently re-read before HP publication.
    canonical_hex: Vec<(ExactActorRef, ConditionBuffDelta)>,
    intrinsic_weapon: Option<IntrinsicWeaponDamage>,
    plan: NativeCombatPlan,
    targets: Vec<Target>,
    shared_extensions: Option<(Option<i64>, bool)>,
    charm_critical: Vec<(ExactActorRef, u16, u16)>,
    pvp_targets: Vec<(ExactActorRef, bool)>,
    delayed_damage_percent: Option<u32>,
    /// Position snapshots are captured only for an active adjacency consumer and revalidated.
    wheel_positions: Vec<(ExactActorRef, crate::foundation::MovementPositionSnapshot)>,
    wheel_link_echo: i64,
    /// The actors straight around the caster: the adjacent monster count rests on them alone.
    wheel_near: Option<oteryn_gameplay_entities::runtime_actor_carrier::PositionedActorsNear>,
    wheel_masterless: Vec<(ExactActorRef, bool)>,
    // Private numerical observations, never caller-authored bypass flags. Each result
    // is minted only after finish_inner applied the real target's source block stage.
    player_block_shielding: Vec<(ExactActorRef, u32)>,
    finished_player_damage: Vec<(ExactActorRef, i64)>,
    resisted_pve_hit: bool,
    damage_components: Vec<DamageComponents>,
}

/// Values whose timing D.1.3 fixes at planting. Original owner observations stay
/// separate, so delayed numerical validation still compares fresh real owners.
#[derive(Debug, Clone)]
pub struct StrikeCastModifiers {
    source_bonus: u32,
    damage_percent: u32,
    wheel_flat_damage: Option<i32>,
    base_damage_augments:
        Vec<oteryn_gameplay_content::content::item_spell_augments::ItemSpellAugment>,
}
impl StrikeCastModifiers {
    pub fn capture(
        attributes: &MagnitudeOwnedAttributes,
        caster: &PlayerSpellState,
        spell_name: &str,
        now_ms: u64,
        canonical_hex: ConditionBuffDelta,
    ) -> Result<Self, Error> {
        let a = attributes.resolved_for_policy();
        let now = now_ms.checked_mul(1000).ok_or(Error::InvalidCondition)?;
        let damage_percent = u32::try_from(
            caster
                .conditions
                .damage_dealt_percent_with_hex_at(now, canonical_hex)
                .ok_or(Error::InvalidCondition)?,
        )
        .map_err(|_| Error::InvalidMagnitude)?
        .checked_add(caster.divine_empowerment_percent(attributes.binding.actor, now))
        .ok_or(Error::InvalidMagnitude)?;
        Ok(Self {
            // Crystal's delayed Combat reads current gem and Focus bonuses.
            source_bonus: needed(a.source_damage_multiplier_percent)?,
            damage_percent,
            wheel_flat_damage: a.wheel_flat_damage,
            base_damage_augments: a.item_augments.iter().filter(|augment| {
                augment.spell.eq_ignore_ascii_case(spell_name)
                    && augment.kind == oteryn_gameplay_content::content::item_spell_augments::ItemSpellAugmentKind::BaseDamage
            }).cloned().collect(),
        })
    }
}

fn invalid<T>() -> Result<T, Error> {
    Err(Error::InvalidBatch)
}
fn needed<T: Copy>(value: Option<T>) -> Result<T, Error> {
    value.ok_or(Error::InvalidBatch)
}
fn apply_base_bonus(value: i64, bps: u32) -> Result<i64, Error> {
    value
        .checked_add(signed_truncate(value as f64 * f64::from(bps) / 10_000.0)?)
        .ok_or(Error::InvalidMagnitude)
}

#[test]
fn c12_item_base_damage_bonus_truncates_before_extensions() -> Result<(), Error> {
    assert_eq!(apply_base_bonus(37, 1_000)?, 40);
    assert_eq!(apply_base_bonus(6, 800)?, 6);
    assert_eq!(apply_base_bonus(50, 800)?, 54);
    Ok(())
}

fn signed_truncate(value: f64) -> Result<i64, Error> {
    if !value.is_finite() || value < i32::MIN as f64 || value > i32::MAX as f64 {
        return Err(Error::InvalidMagnitude);
    }
    Ok(value.trunc() as i64)
}
fn signed_round(value: f64) -> Result<i64, Error> {
    signed_truncate(value.round())
}
// Crystal 201189f soul_war_mechanics.lua:1091-1098 scales BOTH signed
// components for a Player caster, including healing. The callbacks run before
// Game applies Wheel modifiers (game.cpp:7827/7838 and7933/7946).
fn current_cruelty_drain(
    runtime: &ChannelRuntimeV1,
    snapshot: &CompanionSnapshot,
) -> Result<Option<u64>, Error> {
    if !runtime
        .soul_war_health_callback(snapshot.actor)
        .map_err(Error::Owner)?
        .is_some_and(|policy| policy.is_cruelty())
    {
        return Ok(None);
    }
    runtime
        .soul_war_cruelty_drain(snapshot)
        .map_err(Error::Owner)
        .map(|value| Some(value.unwrap_or(2)))
}
fn cruelty_health_component(value: i64, drain: Option<u64>) -> Result<i64, Error> {
    match drain {
        Some(drain) => signed_truncate(value as f64 * (1.0 - drain as f64 / 100.0).max(0.0)),
        None => Ok(value),
    }
}
fn percent(value: i64, multiplier: u32) -> Result<i64, Error> {
    signed_truncate(value as f64 * f64::from(multiplier) / 100.0)
}
fn compound(value: i64, bonus: impl Into<f64>) -> Result<i64, Error> {
    // C++ compound += converts the complete expression, not the isolated bonus.
    signed_truncate(value as f64 + value as f64 * bonus.into() / 100.0)
}
fn analyser_damage_element(
    element: Element,
) -> oteryn_protocol_oteryn::damage_element::DamageElement {
    use oteryn_protocol_oteryn::damage_element::DamageElement as D;
    match element {
        Element::Physical => D::Physical,
        Element::Energy => D::Energy,
        Element::Fire => D::Fire,
        Element::Death => D::Death,
        Element::Ice => D::Ice,
        Element::Earth => D::Earth,
        Element::Holy => D::Holy,
        Element::Healing => D::Untyped,
    }
}

fn element_key(element: Element) -> &'static str {
    match element {
        Element::Physical => "physical",
        Element::Energy => "energy",
        Element::Fire => "fire",
        Element::Death => "death",
        Element::Ice => "ice",
        Element::Earth => "earth",
        Element::Holy => "holy",
        Element::Healing => "healing",
    }
}

fn weapon_damage_element(
    element: oteryn_gameplay_content::content::ProjectV2RangedElement,
) -> Element {
    use oteryn_gameplay_content::content::ProjectV2RangedElement as Ranged;
    match element {
        Ranged::Physical => Element::Physical,
        Ranged::Energy => Element::Energy,
        Ranged::Fire => Element::Fire,
        Ranged::Death => Element::Death,
        Ranged::Ice => Element::Ice,
        Ranged::Earth => Element::Earth,
    }
}
fn condition_attributes(
    state: &PlayerSpellState,
    now_ms: u64,
) -> Result<Option<ConditionValues>, Error> {
    Ok(state
        .conditions
        .attributes_at(now_ms.checked_mul(1000).ok_or(Error::InvalidCondition)?))
}

#[cfg(feature = "qualification-cast-evidence")]
#[derive(Debug, Clone, Copy)]
pub struct BaseDamageEvidence {
    /// The element of the hit; an elemental bond replaces the authored one.
    pub element: &'static str,
    pub before: i64,
    pub after: i64,
    pub critical: bool,
    pub augment_bps: u32,
    pub armor_blocked: i64,
    /// Whether the hit belongs to a spell whose base damage is qualified.
    pub base: bool,
    /// The multiplied roll of a Harmony spender.
    pub harmony: Option<crate::spell::harmony_evidence::HarmonyRoll>,
}

/// Qualified components at the block and final HP stages of a hit.
#[derive(Debug, Clone, Copy)]
pub struct DamageComponents {
    /// The exact target of both components.
    pub target: ExactActorRef,
    /// The primary and secondary components at the final HP owner.
    pub final_parts: [i64; 2],
    /// The secondary component's element.
    pub secondary_element: Option<oteryn_protocol_oteryn::damage_element::DamageElement>,
    finish: DamageFinish,
    hit_bonus: u32,
    effect_ordinal: Option<u16>,
}

impl DamageComponents {
    /// Components after source and target block, before HealthChange.
    pub fn post_block(self) -> [i64; 2] {
        self.finish.post_block
    }

    #[cfg(feature = "qualification-cast-evidence")]
    pub fn base_damage_evidence(self) -> Option<(u16, BaseDamageEvidence)> {
        Some((self.effect_ordinal?, self.finish.base_damage?))
    }

    pub fn matches_effect(self, target: ExactActorRef, ordinal: u16, total: i64) -> bool {
        self.target == target
            && self
                .effect_ordinal
                .is_none_or(|expected| expected == ordinal)
            && self.final_parts[0].checked_add(self.final_parts[1]) == Some(total)
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct DamageFinish {
    post_block: [i64; 2],
    health: u64,
    side_percent: Option<u32>,
    #[cfg(feature = "qualification-cast-evidence")]
    base_damage: Option<BaseDamageEvidence>,
}

/// PREY-0 §7 rounds each damage contribution up. The Talisman
/// contribution that follows it truncates independently.
pub fn boost_creature_damage(amount: i64, prey: u8, talisman: u16) -> i64 {
    if amount <= 0 {
        return amount;
    }
    let amount = i128::from(amount);
    let prey_damage = amount + (amount * i128::from(prey) + 99) / 100;
    let damage = prey_damage * (10_000 + i128::from(talisman)) / 10_000;
    i64::try_from(damage).unwrap_or(i64::MAX)
}

/// Attack points used to divide a skill callback's roll into damage components.
#[derive(Debug, Clone, Copy)]
pub struct IntrinsicWeaponDamage {
    pub physical_attack: u32,
    pub elemental_attack: u32,
    pub element: oteryn_gameplay_content::content::ProjectV2RangedElement,
}

impl IntrinsicWeaponDamage {
    pub(crate) fn from_melee(
        weapon: oteryn_gameplay_combat_rules::resolution::SwingWeapon,
    ) -> Option<Self> {
        let oteryn_gameplay_combat_rules::resolution::SwingWeapon::Melee {
            attack, elemental, ..
        } = weapon
        else {
            return None;
        };
        let (elemental_attack, element) = elemental.unwrap_or((
            0,
            oteryn_gameplay_content::content::ProjectV2RangedElement::Physical,
        ));
        Some(Self {
            physical_attack: attack,
            elemental_attack,
            element,
        })
    }

    pub fn total_attack(self) -> u32 {
        self.physical_attack.saturating_add(self.elemental_attack)
    }
}

impl PreparedMagnitudeOwner {
    /// Race identities come from the already-qualified creature owner snapshots.
    pub fn charm_targets(&self) -> impl Iterator<Item = (ExactActorRef, &str)> {
        self.targets
            .iter()
            .filter_map(|target| match &target.owner {
                TargetOwner::Creature(creature) => {
                    Some((target.actor, creature.state.policy.definition_key.as_str()))
                }
                TargetOwner::Player(_) => None,
            })
    }

    /// Install per-target passive critical contributions before any damage roll.
    /// Chance and extra are hundredths of a percentage point, not multipliers.
    pub fn select_charm_critical(
        &mut self,
        bonuses: Vec<(ExactActorRef, u16, u16)>,
    ) -> Result<(), Error> {
        if self.shared_extensions.is_some()
            || !self.finished_player_damage.is_empty()
            || bonuses.len() > MAX_EFFECTS
        {
            return Err(Error::InvalidBatch);
        }
        for (i, (actor, chance, extra)) in bonuses.iter().enumerate() {
            if bonuses[..i].iter().any(|(other, _, _)| other == actor)
                || !self.charm_targets().any(|(target, _)| target == *actor)
                || *chance > 10_000
                || *extra > 10_000
            {
                return Err(Error::InvalidBatch);
            }
        }
        self.charm_critical = bonuses;
        Ok(())
    }

    /// Immediate AoE leech cardinality from the actual qualified plan, before
    /// zero-damage effects are omitted. Central and combined side beams differ.
    #[must_use]
    pub fn leech_target_count(&self, actor: ExactActorRef) -> Option<usize> {
        let target = self.targets.iter().find(|target| target.actor == actor)?;
        let NativeCombatPlan::Combat(plan) = &self.plan else {
            return None;
        };
        plan.leech_target_count(target.source_id)
    }

    /// Damage classification for advisory committed-outcome emission.
    pub fn analyser_element(&self) -> oteryn_protocol_oteryn::damage_element::DamageElement {
        use oteryn_protocol_oteryn::damage_element::DamageElement as D;
        match &self.plan {
            NativeCombatPlan::Combat(plan) => analyser_damage_element(plan.element),
            _ => D::Untyped,
        }
    }

    /// Component observations in the same order as the emitted damage effects.
    pub fn damage_components(&self) -> impl Iterator<Item = DamageComponents> + '_ {
        self.damage_components.iter().copied()
    }

    /// Apply creature-specific modifiers between the block and HP stages. The
    /// cursor consumes observations in effect order, including repeated targets.
    pub fn apply_creature_damage_modifiers(
        &mut self,
        cursor: &mut usize,
        actor: ExactActorRef,
        ordinal: u16,
        magnitude: i64,
        (prey, talisman, elite): (u8, u16, bool),
    ) -> Result<Option<(i64, i64)>, Error> {
        let Some(offset) = self
            .damage_components
            .get(*cursor..)
            .ok_or(Error::InvalidBatch)?
            .iter()
            .position(|parts| parts.matches_effect(actor, ordinal, magnitude))
        else {
            return Ok(None);
        };
        let index = *cursor + offset;
        *cursor = index + 1;
        let record = self.damage_components[index];
        let target = self
            .targets
            .iter()
            .find(|target| target.actor == actor)
            .ok_or(Error::InvalidBatch)?;
        if !matches!(target.owner, TargetOwner::Creature(_)) {
            return invalid();
        }
        let finish = |prey| {
            let boosted = record
                .finish
                .post_block
                .map(|part| boost_creature_damage(part, prey, talisman));
            let parts = if boosted == record.finish.post_block {
                record.final_parts
            } else {
                self.finish_damage_components(boosted, record.finish, record.hit_bonus, target)?
            };
            Ok::<_, Error>(if elite {
                parts.map(elite_bounty::outgoing_component)
            } else {
                parts
            })
        };
        let total = |[primary, secondary]: [i64; 2]| {
            primary
                .checked_add(secondary)
                .ok_or(Error::InvalidMagnitude)
        };
        let parts = finish(prey)?;
        let final_damage = total(parts)?;
        let leech_damage = if prey == 0 {
            final_damage
        } else {
            total(finish(0)?)?
        };
        self.damage_components[index].final_parts = parts;
        self.damage_components[index].effect_ordinal = Some(ordinal);
        Ok(Some((final_damage, leech_damage)))
    }

    fn damage_dealt_percent(&self) -> Result<u32, Error> {
        if let Some(frozen) = self.delayed_damage_percent {
            return Ok(frozen);
        }
        let canonical = self
            .canonical_hex
            .iter()
            .find(|(actor, _)| *actor == self.attributes.binding.actor)
            .map_or_else(ConditionBuffDelta::default, |(_, delta)| *delta);
        u32::try_from(
            self.caster
                .conditions
                .damage_dealt_percent_with_hex_at(
                    self.now_ms
                        .checked_mul(1000)
                        .ok_or(Error::InvalidCondition)?,
                    canonical,
                )
                .ok_or(Error::InvalidCondition)?,
        )
        .ok()
        .and_then(|percent| {
            percent.checked_add(self.caster.divine_empowerment_percent(
                self.attributes.binding.actor,
                self.now_ms.saturating_mul(1000),
            ))
        })
        .ok_or(Error::InvalidMagnitude)
    }
    /// Retain the damage buffs sampled when the strike was planted.
    /// `attributes` and `caster` remain intact for commit-time owner validation.
    pub fn select_planted_strike(&mut self, snapshot: &StrikeCastModifiers) -> Result<(), Error> {
        self.selected_item_augments.retain(|augment| augment.kind != oteryn_gameplay_content::content::item_spell_augments::ItemSpellAugmentKind::BaseDamage);
        self.selected_item_augments
            .extend(snapshot.base_damage_augments.iter().cloned());
        self.resolved_attributes.wheel_flat_damage = snapshot.wheel_flat_damage;
        self.resolved_attributes.source_damage_multiplier_percent = Some(snapshot.source_bonus);
        self.delayed_damage_percent = Some(snapshot.damage_percent);
        Ok(())
    }
    pub fn select_echo_stance(
        &mut self,
        snapshot: &super::native_delayed::StanceSnapshot,
    ) -> Result<(), Error> {
        self.resolved_attributes.base_critical_chance_permyriad = Some(
            u16::try_from(snapshot.critical_chance_permyriad)
                .map_err(|_| Error::InvalidMagnitude)?,
        );
        self.resolved_attributes.equipment_critical_chance_permyriad = Some(0);
        self.resolved_attributes.base_critical_extra_permyriad = Some(
            i32::try_from(snapshot.critical_damage_permyriad)
                .map_err(|_| Error::InvalidMagnitude)?,
        );
        self.resolved_attributes.equipment_critical_extra_permyriad = Some(0);
        self.resolved_attributes.source_damage_multiplier_percent = Some(
            u32::try_from(snapshot.damage_multiplier_permyriad / 100 - 100)
                .map_err(|_| Error::InvalidMagnitude)?,
        );
        Ok(())
    }
    /// Select only the named instant spell from the original fenced Item observations.
    /// Selection leaves those observations intact for commit-time revalidation.
    pub fn select_item_spell(&mut self, spell: &super::SpellDefinition) -> Result<(), Error> {
        use oteryn_gameplay_content::content::item_spell_augments::ItemSpellAugmentKind as K;
        self.selected_item_augments.clear();
        self.finished_player_damage.clear();
        self.selected_spell = Some(spell.name.clone());
        self.selected_focus_group = spell
            .groups
            .get(1)
            .is_some_and(|group| group.key == "focus");
        self.shared_extensions = None;
        self.resolved_attributes = self.attributes.resolved_for_policy();
        // Crystal wheel:3535-3539 stores gem spell bonuses separately from global
        // critical skill. Projection already performed each gem's source integer cast.
        if let Some(effects) = &self.attributes.wheel_effects {
            let healing =
                u32::try_from(effects.gem_value_milli("base_healing_bonus", &spell.name) / 1_000)
                    .map_err(|_| Error::InvalidMagnitude)?;
            self.resolved_attributes.source_healing_multiplier_percent = Some(
                needed(self.resolved_attributes.source_healing_multiplier_percent)?
                    .checked_add(healing)
                    .ok_or(Error::InvalidMagnitude)?,
            );
        }
        if !matches!(spell.carrier, super::Carrier::Instant { .. }) {
            return Ok(());
        }
        for augment in &self.attributes.item_augments {
            if !augment.spell.eq_ignore_ascii_case(&spell.name) {
                continue;
            }
            match augment.kind {
                K::CriticalHitChance => {
                    let chance = u32::from(needed(
                        self.resolved_attributes.base_critical_chance_permyriad,
                    )?)
                    .checked_add(augment.value)
                    .ok_or(Error::InvalidMagnitude)?;
                    self.resolved_attributes.base_critical_chance_permyriad =
                        Some(chance.min(10000) as u16);
                }
                K::CriticalExtraDamage => {
                    self.resolved_attributes.base_critical_extra_permyriad = Some(
                        needed(self.resolved_attributes.base_critical_extra_permyriad)?
                            .checked_add(
                                i32::try_from(augment.value)
                                    .map_err(|_| Error::InvalidMagnitude)?,
                            )
                            .ok_or(Error::InvalidMagnitude)?,
                    );
                }
                _ => {}
            }
            self.selected_item_augments.push(augment.clone());
        }
        Ok(())
    }

    /// Qualify the entire target set before RNG. Player targets come from the actual
    /// ChannelSpellStates borrow and are compared again by the joined player preflight.
    #[allow(clippy::too_many_arguments)]
    pub fn qualify(
        runtime: &ChannelRuntimeV1,
        caster: &PlayerSpellState,
        actor: ExactActorRef,
        session: GameSessionId,
        attributes: Option<&MagnitudeOwnedAttributes>,
        plan: &NativeCombatPlan,
        bindings: &[LiveActorBinding],
        players: &[(ExactActorRef, &PlayerSpellState)],
        now_ms: u64,
    ) -> Result<Self, Error> {
        Self::qualify_pvp(
            runtime,
            caster,
            actor,
            session,
            attributes,
            plan,
            bindings,
            players,
            now_ms,
            &[],
        )
    }

    /// Same magnitude owner, with the live dispatch's current legal unarmoured player set.
    #[allow(clippy::too_many_arguments)]
    pub fn qualify_pvp(
        runtime: &ChannelRuntimeV1,
        caster: &PlayerSpellState,
        actor: ExactActorRef,
        session: GameSessionId,
        attributes: Option<&MagnitudeOwnedAttributes>,
        plan: &NativeCombatPlan,
        bindings: &[LiveActorBinding],
        players: &[(ExactActorRef, &PlayerSpellState)],
        now_ms: u64,
        pvp_targets: &[(ExactActorRef, bool)],
    ) -> Result<Self, Error> {
        let original = attributes.ok_or(Error::InvalidBatch)?;
        if original.policy == MagnitudePolicy::BaselineTest
            && original
                .owner_revisions
                .is_none_or(|(character, equipment, wheel)| {
                    character == 0
                        || equipment == 0
                        || wheel == Some(0)
                        || (wheel.is_none()
                            && (original.wheel_flat_damage.is_some()
                                || original.wheel_flat_healing.is_some()))
                })
        {
            return invalid();
        }
        let resolved = original.resolved_for_policy();
        let a = &resolved;
        if a.binding.actor != actor
            || a.binding.session != session
            || a.binding.lease_generation == 0
            || a.binding.player_revision != caster.revision()
            || a.binding.content_digest != runtime.content_pin().server_artifact_digest()
            || bindings.len() > MAX_EFFECTS
        {
            return invalid();
        }
        runtime
            .player_control_facts(actor, session)
            .map_err(Error::Owner)?;
        // All configurations must be resolved, even if one particular RNG outcome would
        // make a later stage irrelevant. This keeps rejection independent of RNG.
        let _ = needed(a.base_critical_chance_permyriad)?;
        let _ = needed(a.base_critical_extra_permyriad)?;
        let _ = needed(a.equipment_critical_chance_permyriad)?;
        let _ = needed(a.equipment_critical_extra_permyriad)?;
        let fatal = needed(a.fatal_chance_permyriad)?;
        let penetration = needed(a.armor_penetration_permyriad)?;
        let pierces = a
            .elemental_pierce_permyriad
            .as_ref()
            .ok_or(Error::InvalidBatch)?;
        if fatal.denominator == 0
            || fatal.numerator < 0
            || i128::from(fatal.numerator) > 10000 * i128::from(fatal.denominator)
            || penetration > 10000
            || needed(a.monster_armor_disabled)?
            || a.inactive_extra_stages
                .as_ref()
                .is_none_or(|v| !v.is_empty())
            || needed(a.wheel_flat_damage)? < 0
            || needed(a.wheel_flat_healing)? < 0
        {
            return invalid();
        }
        let _ = needed(a.source_damage_multiplier_percent)?;
        let _ = needed(a.source_healing_multiplier_percent)?;
        let _ = needed(a.healing_dealt_percent)?;
        let mut critical_chance = u32::from(needed(a.equipment_critical_chance_permyriad)?);
        let mut critical_extra = needed(a.equipment_critical_extra_permyriad)?;
        if let Some(ConditionValues::Attributes {
            critical_chance_percent,
            critical_extra_percentage_points,
            ..
        }) = condition_attributes(caster, now_ms)?
        {
            if critical_chance_percent > 0 {
                critical_chance = critical_chance_percent
                    .checked_mul(100)
                    .ok_or(Error::InvalidCondition)?;
            }
            critical_extra = critical_extra
                .checked_add(
                    i32::try_from(
                        critical_extra_percentage_points
                            .checked_mul(100)
                            .ok_or(Error::InvalidCondition)?,
                    )
                    .map_err(|_| Error::InvalidCondition)?,
                )
                .ok_or(Error::InvalidCondition)?;
        }
        if critical_chance
            .checked_add(u32::from(needed(a.base_critical_chance_permyriad)?))
            .is_none_or(|v| v > u32::from(u16::MAX))
            || critical_extra
                .checked_add(needed(a.base_critical_extra_permyriad)?)
                .is_none_or(|v| v < 0)
        {
            return invalid();
        }
        for (i, (element, _)) in pierces.iter().enumerate() {
            if *element == Element::Healing || pierces[..i].iter().any(|v| v.0 == *element) {
                return invalid();
            }
        }
        let (element, block_armor, hits) = match plan {
            NativeCombatPlan::Combat(p) => (p.element, p.block_armor, p.hits.as_slice()),
            NativeCombatPlan::MassSpiritMend { heals, .. } => {
                (Element::Healing, false, heals.as_slice())
            }
            _ => (Element::Healing, false, &[][..]),
        };
        if element != Element::Healing && !pierces.iter().any(|v| v.0 == element) {
            return invalid();
        }
        // Canary chains evaluate each bounce under its due owner, not at cast time.
        // The timer compositor must prepare a fresh single-bounce qualifier.
        if hits.iter().any(|hit| hit.delay_ms != 0) {
            return invalid();
        }
        let mut targets = Vec::new();
        for (i, binding) in bindings.iter().enumerate() {
            if binding.target_atom.is_empty()
                || binding.target_atom.contains('\0')
                || bindings[..i]
                    .iter()
                    .any(|v| v.actor == binding.actor || v.source_id == binding.source_id)
                || !runtime.borrow_exact_actor_lookup().contains(binding.actor)
            {
                return invalid();
            }
            if !hits.iter().any(|hit| hit.target == binding.source_id) {
                continue;
            }
            let owner = if binding.actor == actor {
                TargetOwner::Player(Box::new(caster.clone()))
            } else if let Some((_, state)) = players.iter().find(|v| v.0 == binding.actor) {
                TargetOwner::Player(Box::new((*state).clone()))
            } else {
                TargetOwner::Creature(Box::new(
                    runtime
                        .companion_snapshot(binding.actor)
                        .map_err(Error::Owner)?,
                ))
            };
            if hits.iter().any(|hit| hit.target == binding.source_id) && element != Element::Healing
            {
                if let TargetOwner::Player(_) = &owner {
                    if !pvp_targets.iter().any(|(a, _)| *a == binding.actor) {
                        return invalid();
                    }
                    targets.push(Target {
                        source_id: binding.source_id,
                        actor: binding.actor,
                        atom: binding.target_atom.clone(),
                        owner,
                        cruelty_drain: None,
                        native_health_required: false,
                        native_health: None,
                    });
                    continue;
                }
                let TargetOwner::Creature(creature) = &owner else {
                    return invalid();
                };
                if !creature.state.policy.flags.attackable {
                    return invalid();
                }
                let p = &creature.state.policy;
                let mitigation = p.mitigation.ok_or(Error::InvalidBatch)?;
                if mitigation.denominator == 0
                    || mitigation.numerator < 0
                    || (block_armor && p.armor.is_none())
                    || p.resistances.iter().any(|r| r.percent.denominator == 0)
                {
                    return invalid();
                }
                if creature
                    .state
                    .conditions
                    .attributes_at(now_ms.checked_mul(1000).ok_or(Error::InvalidCondition)?)
                    .is_some()
                {
                    return invalid();
                }
            }
            let cruelty_drain = match &owner {
                TargetOwner::Creature(snapshot) => current_cruelty_drain(runtime, snapshot)?,
                TargetOwner::Player(_) => None,
            };
            let native_health_required = match &owner {
                TargetOwner::Creature(snapshot) => runtime.native_health_event(snapshot.actor)
                    .map_err(Error::Owner)?
                    .is_some_and(|policy| policy.kind() == oteryn_gameplay_content::content::native_monster_callbacks::NativeHealthEventKind::HealthForgotten),
                TargetOwner::Player(_) => false,
            };
            targets.push(Target {
                native_health_required,
                native_health: None,
                cruelty_drain,
                source_id: binding.source_id,
                actor: binding.actor,
                atom: binding.target_atom.clone(),
                owner,
            });
        }
        if hits
            .iter()
            .any(|hit| !targets.iter().any(|v| v.source_id == hit.target))
        {
            return invalid();
        }
        let now_micros = now_ms.checked_mul(1000).ok_or(Error::InvalidCondition)?;
        let mut canonical_hex = vec![(
            actor,
            runtime
                .soulpit_hex_delta(actor, now_micros)
                .map_err(Error::Owner)?,
        )];
        for target in &targets {
            if !canonical_hex
                .iter()
                .any(|(actor, _)| *actor == target.actor)
            {
                canonical_hex.push((
                    target.actor,
                    runtime
                        .soulpit_hex_delta(target.actor, now_micros)
                        .map_err(Error::Owner)?,
                ));
            }
        }
        let mut player_block_shielding = Vec::new();
        if element != Element::Healing {
            for target in &targets {
                if let TargetOwner::Player(state) = &target.owner {
                    let bonus = state
                        .wheel_battle_instinct(
                            runtime,
                            target.actor,
                            now_ms.checked_mul(1_000).ok_or(Error::InvalidMagnitude)?,
                        )
                        .ok_or(Error::SnapshotChanged)?;
                    player_block_shielding.push((target.actor, bonus.shielding));
                }
            }
        }
        let mut wheel_positions = Vec::new();
        if a.wheel_effects
            .as_ref()
            .is_some_and(|effects| effects.active_unique_perks.contains("sanctuary"))
        {
            for current in std::iter::once(actor).chain(targets.iter().map(|target| target.actor)) {
                if !wheel_positions.iter().any(|(old, _)| *old == current) {
                    wheel_positions.push((
                        current,
                        runtime.read_actor_position(current).map_err(Error::Owner)?,
                    ));
                }
            }
        }
        let wheel_near = if a.wheel_effects.as_ref().is_some_and(|effects| {
            effects.active_unique_perks.contains("battle_instinct")
                || effects.active_unique_perks.contains("positional_tactics")
        }) {
            let at = runtime.read_actor_position(actor).map_err(Error::Owner)?;
            Some(
                runtime
                    .positioned_actors_near(at.position(), 1)
                    .map_err(Error::Owner)?,
            )
        } else {
            None
        };
        let mut wheel_masterless = Vec::new();
        if let Some(near) = &wheel_near {
            for (actor, _, session) in near.iter() {
                if session.is_none() {
                    wheel_masterless.push((
                        *actor,
                        runtime
                            .companion_snapshot(*actor)
                            .map_err(Error::Owner)?
                            .state
                            .master
                            .is_none(),
                    ));
                }
            }
        }
        Ok(Self {
            attributes: original.clone(),
            selected_item_augments: Vec::new(),
            resolved_attributes: resolved,
            caster: caster.clone(),
            selected_spell: None,
            selected_focus_group: false,
            now_ms,
            canonical_hex,
            plan: plan.clone(),
            intrinsic_weapon: None,
            targets,
            shared_extensions: None,
            charm_critical: Vec::new(),
            pvp_targets: pvp_targets.to_vec(),
            delayed_damage_percent: None,
            wheel_positions,
            wheel_link_echo: 0,
            wheel_near,
            wheel_masterless,
            player_block_shielding,
            finished_player_damage: Vec::new(),
            resisted_pve_hit: false,
            damage_components: Vec::new(),
        })
    }

    /// Bind current source HEALTHCHANGE DATA from the same sealed all-role
    /// name read as this target preparation. This grants no target legality.
    pub fn bind_native_health_observations(
        &mut self,
        runtime: &ChannelRuntimeV1,
        observations: &[NativeHealthChangeObservation],
    ) -> Result<(), Error> {
        if observations.len() > runtime.actor_slot_capacity() {
            return invalid();
        }
        for observation in observations {
            runtime
                .validate_native_health_change_observation(observation)
                .map_err(Error::Owner)?;
            if observations
                .iter()
                .filter(|other| other.target() == observation.target())
                .count()
                != 1
            {
                return invalid();
            }
        }
        for target in &mut self.targets {
            let observation = observations
                .iter()
                .find(|value| value.target() == target.actor);
            if target.native_health_required && observation.is_none() {
                return invalid();
            }
            if !target.native_health_required && observation.is_some() {
                return invalid();
            }
            target.native_health = observation.cloned();
        }
        Ok(())
    }

    /// Independent actual owner reads are required again before any physical replacement.
    pub fn validate_current(
        &self,
        runtime: &ChannelRuntimeV1,
        caster: &PlayerSpellState,
        attributes: &MagnitudeOwnedAttributes,
        players: &[(ExactActorRef, &PlayerSpellState)],
    ) -> Result<(), Error> {
        self.validate_current_with_lookup(runtime, caster, attributes, &|actor| {
            players
                .iter()
                .find(|(a, _)| *a == actor)
                .map(|(_, player)| *player)
        })
    }
    /// A borrowed owner lookup avoids allocating a temporary roster after source COMMIT.
    pub fn validate_current_with_lookup<'a>(
        &self,
        runtime: &ChannelRuntimeV1,
        caster: &PlayerSpellState,
        attributes: &MagnitudeOwnedAttributes,
        player: &dyn Fn(ExactActorRef) -> Option<&'a PlayerSpellState>,
    ) -> Result<(), Error> {
        if caster != &self.caster || attributes != &self.attributes {
            return Err(Error::SnapshotChanged);
        }
        for (actor, expected) in &self.canonical_hex {
            if runtime
                .soulpit_hex_delta(
                    *actor,
                    self.now_ms
                        .checked_mul(1000)
                        .ok_or(Error::InvalidCondition)?,
                )
                .map_err(Error::Owner)?
                != *expected
            {
                return Err(Error::SnapshotChanged);
            }
        }
        runtime
            .player_control_facts(attributes.binding.actor, attributes.binding.session)
            .map_err(Error::Owner)?;
        if let Some(near) = &self.wheel_near {
            runtime
                .validate_positioned_actors_near(near)
                .map_err(|_| Error::SnapshotChanged)?;
            for (actor, masterless) in &self.wheel_masterless {
                if runtime
                    .companion_snapshot(*actor)
                    .map_err(|_| Error::SnapshotChanged)?
                    .state
                    .master
                    .is_none()
                    != *masterless
                {
                    return Err(Error::SnapshotChanged);
                }
            }
        }
        for (actor, shielding) in &self.player_block_shielding {
            let state = if *actor == attributes.binding.actor {
                Some(caster)
            } else {
                player(*actor)
            }
            .ok_or(Error::SnapshotChanged)?;
            let now = self
                .now_ms
                .checked_mul(1_000)
                .ok_or(Error::InvalidMagnitude)?;
            if state
                .wheel_battle_instinct(runtime, *actor, now)
                .map(|bonus| bonus.shielding)
                != Some(*shielding)
            {
                return Err(Error::SnapshotChanged);
            }
        }
        for (actor, expected) in &self.wheel_positions {
            if runtime.read_actor_position(*actor).map_err(Error::Owner)? != *expected {
                return Err(Error::SnapshotChanged);
            }
        }
        for target in &self.targets {
            if target.native_health_required {
                runtime
                    .validate_native_health_change_observation(
                        target.native_health.as_ref().ok_or(Error::InvalidBatch)?,
                    )
                    .map_err(Error::Owner)?;
            }
            match &target.owner {
                TargetOwner::Creature(before) => {
                    if current_cruelty_drain(runtime, before)? != target.cruelty_drain {
                        return Err(Error::SnapshotChanged);
                    }
                    if runtime
                        .validate_companion_snapshot(before.as_ref())
                        .is_err()
                    {
                        return Err(Error::SnapshotChanged);
                    }
                }
                TargetOwner::Player(before) if target.actor == attributes.binding.actor => {
                    if caster != before.as_ref() {
                        return Err(Error::SnapshotChanged);
                    }
                }
                TargetOwner::Player(before) => {
                    if player(target.actor) != Some(before.as_ref()) {
                        return Err(Error::SnapshotChanged);
                    }
                }
            }
        }
        Ok(())
    }

    /// Prove that every player Damage in this batch is one exact result of this
    /// numerical owner, under the same current caster/target/physical observations.
    /// Generic batches cannot request that the final HP owner skip blockHit.
    pub fn qualify_preprocessed_player_batch<'a>(
        &self,
        runtime: &ChannelRuntimeV1,
        batch: &super::combat_batch::OwnerCombatBatch,
        player: &dyn Fn(ExactActorRef) -> Option<&'a PlayerSpellState>,
    ) -> Result<(), Error> {
        if batch.caster != self.attributes.binding.actor
            || batch.command.game_session_id() != self.attributes.binding.session
            || batch.attacker != self.attributes.binding.character
            || batch.current_lease_generation != self.attributes.binding.lease_generation
            || batch.now_ms != self.now_ms
        {
            return invalid();
        }
        self.validate_current_with_lookup(
            runtime,
            player(batch.caster).ok_or(Error::SnapshotChanged)?,
            &self.attributes,
            player,
        )?;
        let mut used = vec![false; self.finished_player_damage.len()];
        for effect in &batch.effects {
            if runtime.contains_live_creature(effect.target) {
                continue;
            }
            if let super::combat_batch::OwnerCombatChange::Damage { magnitude, .. } = &effect.change
            {
                let index = self
                    .finished_player_damage
                    .iter()
                    .enumerate()
                    .find(|(index, result)| {
                        !used[*index] && **result == (effect.target, *magnitude)
                    })
                    .map(|(index, _)| index)
                    .ok_or(Error::InvalidBatch)?;
                used[index] = true;
            }
        }
        Ok(())
    }

    fn extensions(
        &mut self,
        shared: bool,
        charm_chance: u16,
        draw: &mut dyn FnMut(i64, i64) -> i64,
    ) -> Result<(bool, bool), Error> {
        let a = &self.resolved_attributes;
        let mut skill_chance = u32::from(needed(a.equipment_critical_chance_permyriad)?);
        let mut bonus = needed(a.equipment_critical_extra_permyriad)?;
        if let Some(ConditionValues::Attributes {
            critical_chance_percent,
            critical_extra_percentage_points,
            ..
        }) = condition_attributes(&self.caster, self.now_ms)?
        {
            if critical_chance_percent > 0 {
                skill_chance = critical_chance_percent * 100;
            }
            bonus = bonus
                .checked_add(
                    i32::try_from(critical_extra_percentage_points * 100)
                        .map_err(|_| Error::InvalidMagnitude)?,
                )
                .ok_or(Error::InvalidMagnitude)?;
        }
        let chance = skill_chance
            .checked_add(u32::from(needed(a.base_critical_chance_permyriad)?))
            .ok_or(Error::InvalidMagnitude)?;
        let _ = bonus
            .checked_add(needed(a.base_critical_extra_permyriad)?)
            .ok_or(Error::InvalidMagnitude)?;
        let chance = chance
            .checked_add(u32::from(charm_chance))
            .ok_or(Error::InvalidMagnitude)?;
        // Reuse the uniform draw, not the first target's critical boolean: only
        // the assigned species receives Low Blow's extra threshold. All such
        // targets share the resulting crit, regardless of evaluation order.
        let cached = if shared { self.shared_extensions } else { None };
        let (roll, fatal) = if let Some(value) = cached {
            value
        } else {
            let roll = if chance > 0 || self.charm_critical.iter().any(|(_, chance, _)| *chance > 0)
            {
                Some(checked_draw(draw, 1, 10000)?)
            } else {
                None
            };
            let fatal_chance = needed(a.fatal_chance_permyriad)?;
            let fatal = fatal_chance.numerator > 0
                && i128::from(checked_draw(draw, 0, 10000)?) * i128::from(fatal_chance.denominator)
                    < i128::from(fatal_chance.numerator);
            if shared {
                self.shared_extensions = Some((roll, fatal));
            }
            (roll, fatal)
        };
        Ok((roll.is_some_and(|roll| roll <= i64::from(chance)), fatal))
    }

    pub fn bind_intrinsic_weapon(
        &mut self,
        weapon: oteryn_gameplay_combat_rules::resolution::SwingWeapon,
    ) {
        if let Some(damage) = IntrinsicWeaponDamage::from_melee(weapon) {
            self.bind_intrinsic_weapon_damage(damage);
        }
    }

    pub fn bind_intrinsic_weapon_damage(&mut self, damage: IntrinsicWeaponDamage) {
        if damage.total_attack() > 0
            && matches!(&self.plan, NativeCombatPlan::Combat(combat) if combat.element == Element::Physical)
        {
            self.intrinsic_weapon = Some(damage);
        }
    }

    /// A hostile wild-creature contact with no surviving HP damage.
    pub fn has_resisted_pve_hit(&self) -> bool {
        self.resisted_pve_hit
    }

    /// Retains source healingMap separately from the residual damage; the
    /// actual combat batch owns atomic capped healing followed by damage.
    pub fn finish_with_damage_healing(
        &mut self,
        plan: &NativeCombatPlan,
        hit: &MagnitudePlan,
        binding: &LiveActorBinding,
        draw: &mut dyn FnMut(i64, i64) -> i64,
    ) -> Result<(i64, i64), Error> {
        self.finish_with_player_equipment(plan, hit, binding, draw, &mut |damage, _| Some(damage))
    }

    /// The transport's charged equipment owner resolves protection between the
    /// player's baseline block and Wheel, just as it does for a direct swing.
    pub fn finish_with_player_equipment(
        &mut self,
        plan: &NativeCombatPlan,
        hit: &MagnitudePlan,
        binding: &LiveActorBinding,
        draw: &mut dyn FnMut(i64, i64) -> i64,
        equipment_block: &mut EquipmentBlock<'_>,
    ) -> Result<(i64, i64), Error> {
        let mut healing = 0;
        let mut finish = DamageFinish::default();
        let (primary, secondary, secondary_element) = self.finish_inner(
            plan,
            hit,
            binding,
            (draw, equipment_block),
            &mut healing,
            &mut finish,
        )?;
        let magnitude = primary
            .checked_add(secondary)
            .ok_or(Error::InvalidMagnitude)?;
        // Lowering drops a zero HP effect. Retain contact separately so a committed
        // hit can start combat without awarding damage-based credit or changing ordinals.
        if magnitude == 0
            && hit.magnitude > 0
            && matches!(plan, NativeCombatPlan::Combat(combat) if combat.element != Element::Healing)
            && self.targets.iter().any(|target| {
                target.actor == binding.actor
                    && matches!(&target.owner, TargetOwner::Creature(creature)
                    if creature.state.master.is_none()
                        && !creature.state.policy.is_familiar
                        && creature.state.policy.flags.attackable)
            })
        {
            self.resisted_pve_hit = true;
        }
        if (magnitude > 0 || healing > 0)
            && matches!(plan, NativeCombatPlan::Combat(combat) if combat.element != Element::Healing)
        {
            if self.damage_components.len() >= MAX_EFFECTS {
                return invalid();
            }
            self.damage_components
                .try_reserve(1)
                .map_err(|_| Error::InvalidBatch)?;
            self.damage_components.push(DamageComponents {
                target: binding.actor,
                final_parts: [primary, secondary],
                secondary_element: secondary_element.map(analyser_damage_element),
                finish,
                hit_bonus: hit.bonus_percent,
                effect_ordinal: None,
            });
        }
        if matches!(plan, NativeCombatPlan::Combat(combat) if combat.element != Element::Healing)
            && self.targets.iter().any(|target| {
                target.actor == binding.actor && matches!(target.owner, TargetOwner::Player(_))
            })
        {
            if self.finished_player_damage.len() >= MAX_EFFECTS {
                return invalid();
            }
            self.finished_player_damage
                .try_reserve(1)
                .map_err(|_| Error::InvalidBatch)?;
            self.finished_player_damage.push((binding.actor, magnitude));
        }
        Ok((magnitude, healing))
    }
    pub fn finish(
        &mut self,
        plan: &NativeCombatPlan,
        hit: &MagnitudePlan,
        binding: &LiveActorBinding,
        draw: &mut dyn FnMut(i64, i64) -> i64,
    ) -> Result<i64, Error> {
        self.finish_with_damage_healing(plan, hit, binding, draw)
            .map(|v| v.0)
    }
    fn finish_inner(
        &mut self,
        plan: &NativeCombatPlan,
        hit: &MagnitudePlan,
        binding: &LiveActorBinding,
        (draw, equipment_block): (&mut dyn FnMut(i64, i64) -> i64, &mut EquipmentBlock<'_>),
        damage_healing: &mut i64,
        finish: &mut DamageFinish,
    ) -> Result<(i64, i64, Option<Element>), Error> {
        if plan != &self.plan
            || hit.delay_ms != 0
            || hit.magnitude < 0
            || hit.target != binding.source_id
        {
            return invalid();
        }
        let authored_hits = match plan {
            NativeCombatPlan::Combat(p) => &p.hits,
            NativeCombatPlan::MassSpiritMend { heals, .. } => heals,
            _ => return invalid(),
        };
        if !authored_hits.contains(hit) {
            return invalid();
        }
        let target = self
            .targets
            .iter()
            .find(|t| {
                t.actor == binding.actor
                    && t.source_id == binding.source_id
                    && t.atom == binding.target_atom
            })
            .ok_or(Error::InvalidBatch)?
            .clone();
        if target.native_health_required && target.native_health.is_none() {
            return invalid();
        }
        let (element, armor, shared) = match plan {
            NativeCombatPlan::Combat(p) => (
                p.element,
                p.block_armor,
                p.area.is_some() || p.resolve_critical_and_fatal_once,
            ),
            NativeCombatPlan::MassSpiritMend { .. } => (Element::Healing, false, true),
            _ => return invalid(),
        };
        // Ordinary healing does not roll extensions. Grove's critical heal is rolled
        // after its healing bonuses below (Crystal 201189f game.cpp:7629-7645).
        let (charm_chance, charm_extra) = self
            .charm_critical
            .iter()
            .find(|(actor, _, _)| *actor == binding.actor)
            .map_or((0, 0), |(_, chance, extra)| (*chance, *extra));
        let (critical, fatal) = if element == Element::Healing {
            (false, false)
        } else {
            self.extensions(shared, charm_chance, draw)?
        };
        let a = &self.resolved_attributes;
        let raw = signed_truncate(hit.magnitude as f64)?;
        // Crystal splits the callback roll by attack points and rounds each component.
        let (raw, secondary) = if let Some(damage) = self
            .intrinsic_weapon
            .filter(|damage| damage.elemental_attack > 0)
        {
            let factor = f64::from(damage.elemental_attack)
                / (f64::from(damage.physical_attack) + f64::from(damage.elemental_attack));
            let secondary_value = signed_round(raw as f64 * factor)?;
            (
                signed_round(raw as f64 * (1.0 - factor))?,
                Some((weapon_damage_element(damage.element), secondary_value)),
            )
        } else {
            (raw, None)
        };
        let critical_bonus = if critical {
            Some(
                self.critical_extra()?
                    .checked_add(i32::from(charm_extra))
                    .ok_or(Error::InvalidMagnitude)?,
            )
        } else {
            None
        };
        let item_augments = |element| {
            self.selected_item_augments.iter().filter(move |augment| {
                use oteryn_gameplay_content::content::item_spell_augments::ItemSpellAugmentKind as K;
                matches!((augment.kind, element), (K::BaseHealing, Element::Healing))
                    || (augment.kind == K::BaseDamage && element != Element::Healing)
            })
        };
        let apply_item_bonus = |value, element| {
            item_augments(element).try_fold(value, |value, augment| {
                apply_base_bonus(value, augment.value)
            })
        };
        let apply_raw_bonuses = |mut value: i64, element| -> Result<i64, Error> {
            value = apply_item_bonus(value, element)?;
            if let Some(bonus) = critical_bonus {
                value = signed_truncate(value as f64 * (1.0 + f64::from(bonus) / 10000.0))?;
            }
            if fatal {
                value = value
                    .checked_add(signed_round(value as f64 * 0.6)?)
                    .ok_or(Error::InvalidMagnitude)?;
            }
            Ok(value)
        };
        #[cfg(feature = "qualification-cast-evidence")]
        let base = self.selected_spell.as_deref().is_some_and(|spell| {
            // The spender under test and the builder that feeds it.
            spell.eq_ignore_ascii_case("greater tiger clash")
                || spell.eq_ignore_ascii_case("swift jab")
        });
        #[cfg(feature = "qualification-cast-evidence")]
        let harmony = self
            .selected_spell
            .as_ref()
            .and_then(|_| crate::spell::harmony_evidence::latest(raw));
        #[cfg(feature = "qualification-cast-evidence")]
        let base_damage = if secondary.is_none()
            && matches!(target.owner, TargetOwner::Creature(_))
            && (base || harmony.is_some())
        {
            let augment_bps = item_augments(element)
                .try_fold(0_u32, |bps, augment| bps.checked_add(augment.value))
                .ok_or(Error::InvalidMagnitude)?;
            Some(BaseDamageEvidence {
                element: element_key(element),
                before: raw,
                after: apply_item_bonus(raw, element)?,
                critical,
                augment_bps,
                armor_blocked: 0,
                base,
                harmony,
            })
        } else {
            None
        };
        let mut value = apply_raw_bonuses(raw, element)?;
        let party = self
            .caster
            .virtue_party_bonuses(self.now_ms.saturating_mul(1_000));
        if element == Element::Healing {
            value = percent(value, needed(a.healing_dealt_percent)?)?;
            value = target.native_primary(value)?;
            value = cruelty_health_component(value, target.cruelty_drain)?;
            if target.cruelty_drain.is_some() && value == 0 {
                return Ok((0, 0, None));
            }
            value = compound(
                value,
                needed(a.source_healing_multiplier_percent)?
                    .checked_add(hit.bonus_percent)
                    .ok_or(Error::InvalidMagnitude)?,
            )?;
            value = value
                .checked_add(i64::from(needed(a.wheel_flat_healing)?))
                .ok_or(Error::InvalidMagnitude)?;
            value = self.finish_wheel_healing(value.max(0), &target, draw)?;
            // Crystal game.cpp:7837-7841 applies Wheel before named-spell Sustain/aura.
            if self.selected_spell.is_some() {
                value = percent(value, self.caster.sustain_healing_percent())?;
                value = percent(value, 100 + party.spell_healing)?;
            }
            if let TargetOwner::Player(player) = &target.owner {
                let canonical = self
                    .canonical_hex
                    .iter()
                    .find(|(actor, _)| *actor == target.actor)
                    .map_or_else(ConditionBuffDelta::default, |(_, delta)| *delta);
                let retained = player
                    .conditions
                    .healing_received_percent_with_hex_at(
                        self.now_ms
                            .checked_mul(1000)
                            .ok_or(Error::InvalidCondition)?,
                        canonical,
                    )
                    .ok_or(Error::InvalidCondition)?;
                value = percent(
                    value,
                    u32::try_from(retained).map_err(|_| Error::InvalidMagnitude)?,
                )?;
            }
            return Ok((value.max(0), 0, None));
        }
        let mut secondary = secondary
            .map(|(element, raw)| apply_raw_bonuses(raw, element).map(|value| (element, value)))
            .transpose()?;
        let offence = self.caster.equipped_offence();
        if let Some(damage) = self.intrinsic_weapon
            && offence.elemental_conversion.is_some()
        {
            // Weapon imbuement replaces any intrinsic component after critical
            // and fatal, including on weapons whose intrinsic damage is physical.
            let raw = secondary.map_or(0, |(_, raw)| raw);
            let (physical, converted, element) = offence
                .convert_physical(value, raw, damage.element)
                .ok_or(Error::InvalidMagnitude)?;
            value = physical;
            if secondary.is_some() || converted != 0 {
                secondary = Some((weapon_damage_element(element), converted));
            }
        }
        value = percent(value, 100 + party.spell_damage)?;
        if let Some(side) = hit.side_percent {
            value = signed_round(value as f64 * f64::from(side) / 100.0)?;
        }
        let secondary = secondary
            .map(|(element, raw)| -> Result<_, Error> {
                let value = percent(raw, 100 + party.spell_damage)?;
                let value = if let Some(side) = hit.side_percent {
                    signed_round(value as f64 * f64::from(side) / 100.0)?
                } else {
                    value
                };
                Ok((element, value))
            })
            .transpose()?;
        let secondary_element = secondary.map(|(element, _)| element);
        let damage_dealt = self.damage_dealt_percent()?;
        let (health, maximum) = Self::target_health(&target)?;
        #[cfg(feature = "qualification-cast-evidence")]
        let mut armor_blocked = 0;
        let (primary, secondary, health, side_percent) = match &target.owner {
            TargetOwner::Player(target_state) => {
                let mut block = |element, raw, check_armor| {
                    self.player_component(
                        &target,
                        target_state,
                        element,
                        raw,
                        (damage_dealt, check_armor),
                        (&mut *draw, &mut *equipment_block),
                    )
                };
                let primary = block(element, value, armor)?;
                let secondary = secondary
                    .map(|(element, raw)| block(element, raw, false))
                    .transpose()?
                    .unwrap_or(0);
                (primary, secondary, health, None)
            }
            TargetOwner::Creature(creature) => {
                let policy = &creature.state.policy;
                let healing = |element, raw| {
                    policy
                        .damage_healing(element_key(element), raw)
                        .map_err(Error::Owner)
                };
                *damage_healing = healing(element, value)?
                    .checked_add(
                        secondary
                            .map(|(element, raw)| healing(element, raw))
                            .transpose()?
                            .unwrap_or(0),
                    )
                    .ok_or(Error::InvalidMagnitude)?;
                let health = health
                    .saturating_add(
                        u64::try_from(*damage_healing).map_err(|_| Error::InvalidMagnitude)?,
                    )
                    .min(maximum);
                let mut block = |element, raw, primary| {
                    self.creature_component(
                        policy,
                        element,
                        percent(raw, damage_dealt)?,
                        primary && armor,
                        draw,
                        #[cfg(feature = "qualification-cast-evidence")]
                        &mut armor_blocked,
                    )
                };
                let primary = block(element, value, true)?;
                let secondary = secondary
                    .map(|(element, raw)| block(element, raw, false))
                    .transpose()?
                    .unwrap_or(0);
                (primary, secondary, health, hit.side_percent)
            }
        };
        *finish = DamageFinish {
            post_block: [primary, secondary],
            health,
            side_percent,
            #[cfg(feature = "qualification-cast-evidence")]
            base_damage: base_damage.map(|mut evidence| {
                evidence.armor_blocked = armor_blocked;
                evidence
            }),
        };
        let [primary, secondary] =
            self.finish_damage_components(finish.post_block, *finish, hit.bonus_percent, &target)?;
        Ok((primary, secondary, secondary_element))
    }

    fn finish_damage_components(
        &self,
        [mut primary, mut secondary]: [i64; 2],
        finish: DamageFinish,
        hit_bonus: u32,
        target: &Target,
    ) -> Result<[i64; 2], Error> {
        let a = &self.resolved_attributes;
        if matches!(target.owner, TargetOwner::Creature(_)) {
            if primary > 0 {
                primary = target
                    .native_primary(primary.checked_neg().ok_or(Error::InvalidMagnitude)?)?
                    .checked_neg()
                    .ok_or(Error::InvalidMagnitude)?;
            }
            primary = cruelty_health_component(primary, target.cruelty_drain)?;
            secondary = cruelty_health_component(secondary, target.cruelty_drain)?;
        }
        if primary == 0 && secondary == 0 {
            return Ok([0, 0]);
        }
        let base_bonus = needed(a.source_damage_multiplier_percent)?
            .checked_add(hit_bonus)
            .ok_or(Error::InvalidMagnitude)?;
        let bonus = f64::from(base_bonus) + self.selected_wheel_damage_bonus()?;
        let finish_component = |value: i64, primary: bool| -> Result<i64, Error> {
            if value == 0 && !primary {
                return Ok(0);
            }
            let mut flat = i64::from(needed(a.wheel_flat_damage)?);
            if let Some(side) = finish.side_percent {
                flat = signed_round(flat as f64 * f64::from(side) / 100.0)?;
            }
            self.finish_wheel_damage(
                compound(value, bonus)?
                    .checked_add(flat)
                    .ok_or(Error::InvalidMagnitude)?,
                target,
                finish.health,
            )
        };
        Ok([
            finish_component(primary, true)?,
            finish_component(secondary, false)?,
        ])
    }

    fn player_component(
        &self,
        target: &Target,
        target_state: &PlayerSpellState,
        element: Element,
        value: i64,
        (damage_dealt, check_armor): (u32, bool),
        (draw, equipment_block): (&mut dyn FnMut(i64, i64) -> i64, &mut EquipmentBlock<'_>),
    ) -> Result<i64, Error> {
        let black = self
            .pvp_targets
            .iter()
            .find(|(a, _)| *a == target.actor)
            .ok_or(Error::InvalidBatch)?
            .1;
        // Crystal combat.cpp:796-801 halves PvP before target blockHit and
        // game.cpp:7945-7946 applies Wheel multipliers/flat afterwards.
        let pvp = oteryn_gameplay_combat_rules::pvp::pvp_damage(
            u32::try_from(value.max(0)).map_err(|_| Error::InvalidMagnitude)?,
            black,
        );
        let pvp = u32::try_from(percent(i64::from(pvp), damage_dealt)?)
            .map_err(|_| Error::InvalidMagnitude)?;
        let armor_reduction = if check_armor && pvp > 0 {
            use oteryn_gameplay_combat_rules::attack::{AttackConstants, armor_reduction_bounds};
            let constants = AttackConstants::checked_in().ok_or(Error::InvalidBatch)?;
            let (minimum, maximum) =
                armor_reduction_bounds(constants, target_state.equipped_armor());
            if minimum == maximum {
                minimum
            } else {
                u32::try_from(checked_draw(draw, i64::from(minimum), i64::from(maximum))?)
                    .map_err(|_| Error::InvalidMagnitude)?
            }
        } else {
            0
        };
        let shielding = self
            .player_block_shielding
            .iter()
            .find(|(actor, _)| *actor == target.actor)
            .ok_or(Error::InvalidBatch)?
            .1;
        let kind = crate::player_lethal::PlayerHitKind::from_element(Some(element_key(element)));
        let now_us = self
            .now_ms
            .checked_mul(1_000)
            .ok_or(Error::InvalidMagnitude)?;
        let blocked = target_state
            .after_player_baseline(pvp.saturating_sub(armor_reduction), kind, shielding, now_us)
            .ok_or(Error::InvalidMagnitude)?;
        let mut value = i64::from(equipment_block(blocked, kind).ok_or(Error::InvalidMagnitude)?);
        use oteryn_gameplay_content::content::ReferenceResistanceKind as Resistance;
        let resistance = match element {
            Element::Physical => Resistance::Physical,
            Element::Energy => Resistance::Energy,
            Element::Fire => Resistance::Fire,
            Element::Death => Resistance::Death,
            Element::Ice => Resistance::Ice,
            Element::Earth => Resistance::Earth,
            Element::Holy => Resistance::Holy,
            Element::Healing => return invalid(),
        };
        if let Some(protection) = target_state.equipped_element_protection(resistance) {
            protection.validate().map_err(|_| Error::InvalidMagnitude)?;
            // EQUIP-0: clamp the signed sum to +/-100%, then truncate the
            // removed portion once, before Wheel resistance and Avatar.
            let (numerator, denominator) =
                if protection.numerator.unsigned_abs() / protection.denominator >= 100 {
                    (protection.numerator.signum() * 100, 1)
                } else {
                    (protection.numerator, protection.denominator)
                };
            let divisor = i64::try_from(denominator)
                .ok()
                .and_then(|denominator| denominator.checked_mul(100))
                .ok_or(Error::InvalidMagnitude)?;
            let removed = value
                .checked_mul(numerator)
                .and_then(|value| value.checked_div(divisor))
                .ok_or(Error::InvalidMagnitude)?;
            value = value.checked_sub(removed).ok_or(Error::InvalidMagnitude)?;
        }
        value = i64::from(
            target_state
                .after_wheel_block(
                    u32::try_from(value).map_err(|_| Error::InvalidMagnitude)?,
                    kind,
                    now_us,
                )
                .ok_or(Error::InvalidMagnitude)?,
        );
        Ok(value)
    }

    fn creature_component(
        &self,
        policy: &oteryn_gameplay_content::content::creature_policy::CompiledCreaturePolicy,
        element: Element,
        mut value: i64,
        armor: bool,
        draw: &mut dyn FnMut(i64, i64) -> i64,
        #[cfg(feature = "qualification-cast-evidence")] armor_blocked: &mut i64,
    ) -> Result<i64, Error> {
        let a = &self.resolved_attributes;
        let key = element_key(element);
        if policy.damage_immunities.iter().any(|v| v == key) {
            return Ok(0);
        }
        if armor {
            let base = policy.armor.ok_or(Error::InvalidBatch)?;
            let penetration = if element == Element::Physical {
                needed(a.armor_penetration_permyriad)?
            } else {
                0
            };
            let armor_value =
                signed_round(f64::from(base) * (1.0 - f64::from(penetration) / 10000.0))?;
            // TibiaWiki's Armor Reduction bounds, as in ordinary weapon combat.
            let minimum = armor_value / 2;
            let maximum = (2 * minimum - 1).max(0);
            let blocked = if minimum == maximum {
                minimum
            } else {
                checked_draw(draw, minimum, maximum)?
            };
            #[cfg(feature = "qualification-cast-evidence")]
            {
                *armor_blocked = blocked;
            }
            value = value.saturating_sub(blocked).max(0);
        }
        let mitigation = policy.mitigation.ok_or(Error::InvalidBatch)?;
        let mitigation_percent =
            (mitigation.numerator as f64 / mitigation.denominator as f64).min(30.0);
        value = signed_truncate(value as f64 - value as f64 * mitigation_percent / 100.0)?;
        let resistance = policy
            .resistances
            .iter()
            .find(|v| v.damage_type == key)
            .map(|v| v.percent.numerator as f64 / v.percent.denominator as f64)
            .unwrap_or(0.0);
        let original = 100.0 - resistance;
        // Crystal monster.cpp:949-964: bow Ballistic subtracts two resistance
        // points, including Physical; it is not the generic elemental-pierce cap.
        let ballistic = matches!(element, Element::Physical | Element::Holy)
            && a.wheel_effects
                .as_ref()
                .is_some_and(|effects| effects.active_unique_perks.contains("ballistic_mastery"))
            && self
                .caster
                .wheel_equipment()
                .and_then(|hands| hands.ammunition())
                == Some(oteryn_gameplay_content::content::ReferenceAmmoType::Arrow);
        let mut sensitivity = original + if ballistic { 2.0 } else { 0.0 };
        if element != Element::Physical && original > 0.0 {
            let mut pierce = f64::from(
                a.elemental_pierce_permyriad
                    .as_ref()
                    .and_then(|v| v.iter().find(|v| v.0 == element))
                    .ok_or(Error::InvalidBatch)?
                    .1,
            ) / 100.0;
            if sensitivity < 100.0 {
                let full = pierce.min(100.0 - sensitivity);
                sensitivity += full;
                pierce -= full;
            }
            sensitivity = (sensitivity + pierce / 2.0).min(original.max(original * 2.0));
        }
        Ok(signed_round(value as f64 * sensitivity / 100.0)?.max(0))
    }

    fn critical_extra(&self) -> Result<i32, Error> {
        let a = &self.resolved_attributes;
        let mut bonus = needed(a.equipment_critical_extra_permyriad)?
            .checked_add(needed(a.base_critical_extra_permyriad)?)
            .ok_or(Error::InvalidMagnitude)?;
        if let Some(ConditionValues::Attributes {
            critical_extra_percentage_points,
            ..
        }) = condition_attributes(&self.caster, self.now_ms)?
        {
            bonus = bonus
                .checked_add(
                    i32::try_from(
                        critical_extra_percentage_points
                            .checked_mul(100)
                            .ok_or(Error::InvalidMagnitude)?,
                    )
                    .map_err(|_| Error::InvalidMagnitude)?,
                )
                .ok_or(Error::InvalidMagnitude)?;
        }
        if let Some(effects) = &a.wheel_effects {
            let global = effects.gem_value_milli("critical_extra_damage", "Critical Extra Damage");
            let spell = self.selected_spell.as_deref().map_or(0, |name| {
                effects.gem_value_milli("critical_extra_damage", name)
            });
            // Thousandths percent -> hundredths percent. Global fractions survive;
            // the projection has already truncated each spell-specific int bonus.
            let extra = global.checked_add(spell).ok_or(Error::InvalidMagnitude)? / 10;
            bonus = bonus
                .checked_add(i32::try_from(extra).map_err(|_| Error::InvalidMagnitude)?)
                .ok_or(Error::InvalidMagnitude)?;
        }
        // Crystal player_wheel.cpp:3048-3055 contributes 1000 permyriad with bolts.
        if a.wheel_effects
            .as_ref()
            .is_some_and(|effects| effects.active_unique_perks.contains("ballistic_mastery"))
            && self
                .caster
                .wheel_equipment()
                .and_then(|hands| hands.ammunition())
                == Some(oteryn_gameplay_content::content::ReferenceAmmoType::Bolt)
        {
            bonus = bonus.checked_add(1000).ok_or(Error::InvalidMagnitude)?;
        }
        Ok(bonus)
    }

    fn target_health(target: &Target) -> Result<(u64, u64), Error> {
        match &target.owner {
            TargetOwner::Player(state) => Ok((
                u64::from(state.health),
                u64::from(state.character_facts().max_health),
            )),
            TargetOwner::Creature(state) => Ok((
                u64::try_from(state.health).map_err(|_| Error::InvalidMagnitude)?,
                u64::try_from(state.maximum_health).map_err(|_| Error::InvalidMagnitude)?,
            )),
        }
    }

    fn finish_wheel_damage(&self, value: i64, target: &Target, health: u64) -> Result<i64, Error> {
        let Some(effects) = &self.resolved_attributes.wheel_effects else {
            return Ok(value);
        };
        // Crystal 201189f game.cpp:7681-7685,7708-7721 adds Ascetic after
        // normal Wheel flat damage and before Sanctuary for each damage component.
        // Canary 47dfd51f party.cpp:308-322 also supplies integer-half Mantra
        // from the party's Guiding Presence holder.
        let ascetic = self.caster.ascetic_attack_bonus_at(
            effects
                .revelation_stages
                .get("ascetic")
                .copied()
                .unwrap_or(0),
            self.now_ms
                .checked_mul(1_000)
                .ok_or(Error::InvalidMagnitude)?,
        );
        let value = value
            .checked_add(i64::from(ascetic))
            .ok_or(Error::InvalidMagnitude)?;
        let (_, maximum) = Self::target_health(target)?;
        let two_handed = self
            .caster
            .wheel_equipment()
            .is_some_and(|hands| hands.two_handed());
        let value = compound(
            value,
            effects.combat_mastery_percent(health, maximum, two_handed),
        )?;
        self.finish_sanctuary(value, target.actor)
    }

    fn finish_sanctuary(&self, mut value: i64, target: ExactActorRef) -> Result<i64, Error> {
        if !self
            .resolved_attributes
            .wheel_effects
            .as_ref()
            .is_some_and(|effects| effects.active_unique_perks.contains("sanctuary"))
        {
            return Ok(value);
        }
        let factor = self.caster.wheel_sanctuary_percent(
            self.selected_spell.as_deref(),
            self.now_ms.saturating_mul(1000),
        );
        value = signed_round(value as f64 * f64::from(factor) / 100.0)?;
        let caster = self.attributes.binding.actor;
        if caster != target {
            let at = self
                .wheel_positions
                .iter()
                .find(|(actor, _)| *actor == caster)
                .ok_or(Error::InvalidBatch)?
                .1
                .position();
            let to = self
                .wheel_positions
                .iter()
                .find(|(actor, _)| *actor == target)
                .ok_or(Error::InvalidBatch)?
                .1
                .position();
            if at.floor == to.floor && at.x.abs_diff(to.x) <= 1 && at.y.abs_diff(to.y) <= 1 {
                value = signed_round(value as f64 * 1.10)?;
            }
        }
        Ok(value)
    }

    fn finish_wheel_healing(
        &mut self,
        mut value: i64,
        target: &Target,
        draw: &mut dyn FnMut(i64, i64) -> i64,
    ) -> Result<i64, Error> {
        let a = &self.resolved_attributes;
        let Some(effects) = &a.wheel_effects else {
            return Ok(value);
        };
        // A named real spell/rune is required. Potion, Gift and link echoes never select it.
        if self.selected_spell.is_some() && effects.active_unique_perks.contains("battle_healing") {
            // Crystal game.cpp:7608-7617: shield triples the 10% bonus; historical
            // official reference data's doubled bonus is deliberately not executable here.
            let multiplier = if self
                .caster
                .wheel_equipment()
                .is_some_and(|hands| hands.real_shield())
            {
                130
            } else {
                110
            };
            value = signed_round(value as f64 * f64::from(multiplier) / 100.0)?;
        }
        if effects.active_unique_perks.contains("healing_link")
            && matches!(
                self.selected_spell.as_deref(),
                Some("Nature's Embrace" | "Heal Friend")
            )
        {
            // Crystal wheel:3507-3513,3881-3888/game:7622-7626. Echo is based on
            // the uncapped value and reenters as an unnamed heal: no Battle/Grove critical.
            let echo = value.checked_mul(25).ok_or(Error::InvalidMagnitude)? / 100;
            if echo > 0 {
                let echo = echo
                    .checked_add(i64::from(needed(a.wheel_flat_healing)?))
                    .ok_or(Error::InvalidMagnitude)?;
                let echo = self.finish_sanctuary(echo, a.binding.actor)?;
                self.wheel_link_echo = self
                    .wheel_link_echo
                    .checked_add(echo)
                    .ok_or(Error::InvalidMagnitude)?;
            }
        }
        if effects
            .revelation_stages
            .get("blessing_of_the_grove")
            .copied()
            .unwrap_or(0)
            > 0
        {
            let (health, maximum) = Self::target_health(target)?;
            let bonus =
                effects.grove_healing_bonus_milli(health, maximum, target.actor == a.binding.actor);
            value = signed_truncate(value as f64 + value as f64 * bonus as f64 / 100_000.0)?;
            if self.selected_spell.is_some() {
                let mut chance = u32::from(needed(a.equipment_critical_chance_permyriad)?);
                if let Some(ConditionValues::Attributes {
                    critical_chance_percent,
                    ..
                }) = condition_attributes(&self.caster, self.now_ms)?
                    && critical_chance_percent > 0
                {
                    chance = critical_chance_percent
                        .checked_mul(100)
                        .ok_or(Error::InvalidMagnitude)?;
                }
                chance = chance
                    .checked_add(u32::from(needed(a.base_critical_chance_permyriad)?))
                    .ok_or(Error::InvalidMagnitude)?;
                // Crystal uses a 1..100 draw multiplied by 100, per healed target, no fatal roll.
                if chance > 0 && checked_draw(draw, 1, 100)? * 100 <= i64::from(chance) {
                    value = signed_truncate(
                        value as f64 * (1.0 + f64::from(self.critical_extra()?) / 10000.0),
                    )?;
                }
            }
        }
        self.finish_sanctuary(value.max(0), target.actor)
    }

    /// Crystal combat.cpp:197-208 and wheel:3510 read these for each real Combat.
    /// Retaining the source's raw/stance snapshot must not erase fresh Wheel bonuses.
    fn selected_wheel_damage_bonus(&self) -> Result<f64, Error> {
        let Some(spell) = self.selected_spell.as_deref() else {
            return Ok(0.0);
        };
        let gem_milli = self.attributes.wheel_effects.as_ref().map_or(0, |effects| {
            effects.gem_value_milli("base_damage_bonus", spell)
        });
        let focus = self.caster.wheel_focus_damage_percent(
            self.now_ms
                .checked_mul(1_000)
                .ok_or(Error::InvalidMagnitude)?,
        );
        Ok(f64::from(focus)
            + f64::from(u32::try_from(gem_milli).map_err(|_| Error::InvalidMagnitude)?) / 1_000.0)
    }

    /// Commit-time caster successor for an actual Combat, including a delayed strike.
    /// A marker-only scheduled cast has no Combat and does not call this method.
    pub fn apply_wheel_cast_state(&self, next: &mut PlayerSpellState) -> Result<(), Error> {
        if self.selected_spell.is_some() {
            next.complete_wheel_focus_cast(
                self.selected_focus_group,
                self.now_ms.checked_mul(1_000).ok_or(Error::InvalidBatch)?,
            )
            .ok_or(Error::InvalidBatch)?;
        }
        Ok(())
    }

    /// Lower the link echo through the same atomic batch and replay receipt as its parent heal.
    pub fn append_wheel_healing_echo(
        &mut self,
        lowered: &mut super::combat_batch::LoweredNativeCombat,
    ) -> Result<(), Error> {
        use super::combat_batch::{OwnerCombatChange, OwnerCombatEffect};
        if self.wheel_link_echo == 0 {
            return Ok(());
        }
        let batch = &mut lowered.batch;
        if batch.caster != self.attributes.binding.actor
            || batch.command.game_session_id() != self.attributes.binding.session
        {
            return Err(Error::InvalidBatch);
        }
        if usize::from(lowered.next_sub_ordinal) >= MAX_EFFECTS {
            return Err(Error::TooManyEffects);
        }
        batch.effects.push(OwnerCombatEffect {
            target: batch.caster,
            sub_ordinal: lowered.next_sub_ordinal,
            change: OwnerCombatChange::Heal {
                target_atom: super::combat_execution::actor_atom(batch.caster),
                magnitude: self.wheel_link_echo,
            },
        });
        lowered.next_sub_ordinal = lowered
            .next_sub_ordinal
            .checked_add(1)
            .ok_or(Error::TooManyEffects)?;
        self.wheel_link_echo = 0;
        Ok(())
    }
}

fn checked_draw(draw: &mut dyn FnMut(i64, i64) -> i64, min: i64, max: i64) -> Result<i64, Error> {
    let value = draw(min, max);
    if min > max || !(min..=max).contains(&value) {
        return Err(Error::InvalidMagnitude);
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::content::{ReferenceRationalPercent, ReferenceResistanceKind};
    use crate::foundation::{ChannelId, WorldId};
    use crate::spell::Vocation;
    use crate::spell::cast::CharacterCastFacts;
    use crate::spell::native_combat::CombatPlan;

    mod armor_reduction;

    fn id(n: u8) -> [u8; 16] {
        let mut id = [n; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    }

    fn player() -> PlayerSpellState {
        PlayerSpellState::new(
            CharacterCastFacts {
                vocation: Vocation::Knight,
                level: 100,
                magic_level: 1,
                max_health: 1000,
                max_mana: 100,
                max_soul: 100,
            },
            0,
            0,
        )
        .expect("player")
    }

    fn baseline_attributes(actor: ExactActorRef) -> MagnitudeOwnedAttributes {
        MagnitudeOwnedAttributes {
            policy: MagnitudePolicy::BaselineTest,
            item_augments: vec![],
            owner_revisions: None,
            binding: MagnitudeOwnerBinding {
                actor,
                session: GameSessionId::decode(&id(3)).expect("session"),
                character: CharacterId::decode(&id(4)).expect("character"),
                lease_generation: 1,
                player_revision: 1,
                content_digest: [0; 32],
            },
            base_critical_chance_permyriad: None,
            base_critical_extra_permyriad: None,
            equipment_critical_chance_permyriad: None,
            equipment_critical_extra_permyriad: None,
            fatal_chance_permyriad: None,
            armor_penetration_permyriad: None,
            elemental_pierce_permyriad: None,
            wheel_effects: None,
            wheel_flat_damage: None,
            wheel_flat_healing: None,
            source_damage_multiplier_percent: None,
            source_healing_multiplier_percent: None,
            healing_dealt_percent: None,
            monster_armor_disabled: None,
            inactive_extra_stages: None,
        }
    }

    #[test]
    fn planted_strike_snapshots_divine_empowerment_until_impact() {
        let actor = ExactActorRef::transport_fixture(
            WorldId::decode(&id(1)).expect("world"),
            ChannelId::decode(&id(2)).expect("channel"),
        );
        let attributes = baseline_attributes(actor);
        let mut caster = player();
        let tile = crate::spell::chain::TilePosition {
            x: 10,
            y: 10,
            floor: 7,
        };
        caster.install_divine_empowerment(actor, vec![tile], tile, 2_000_000, 1_000_000, 15, 0);
        let snapshot = StrikeCastModifiers::capture(
            &attributes,
            &caster,
            "Divine Grenade",
            1_000,
            ConditionBuffDelta::default(),
        )
        .expect("plant");
        assert_eq!(snapshot.damage_percent, 115);
        let expired = StrikeCastModifiers::capture(
            &attributes,
            &caster,
            "Divine Grenade",
            2_000,
            ConditionBuffDelta::default(),
        )
        .expect("plant after expiry");
        assert_eq!(expired.damage_percent, 100);
    }

    #[test]
    fn pvp_spell_damage_applies_current_equipment_for_every_element() {
        for (element, kind) in [
            (Element::Physical, ReferenceResistanceKind::Physical),
            (Element::Fire, ReferenceResistanceKind::Fire),
            (Element::Ice, ReferenceResistanceKind::Ice),
            (Element::Energy, ReferenceResistanceKind::Energy),
            (Element::Earth, ReferenceResistanceKind::Earth),
            (Element::Death, ReferenceResistanceKind::Death),
            (Element::Holy, ReferenceResistanceKind::Holy),
        ] {
            for (protection, expected) in [(25, 75), (-25, 125), (100, 0)] {
                let actor = ExactActorRef::transport_fixture(
                    WorldId::decode(&id(1)).expect("world"),
                    ChannelId::decode(&id(2)).expect("channel"),
                );
                let binding = LiveActorBinding {
                    source_id: 1,
                    actor,
                    target_atom: "target".into(),
                };
                let hit = MagnitudePlan {
                    target: 1,
                    magnitude: 200,
                    bonus_percent: 0,
                    side_percent: None,
                    delay_ms: 0,
                };
                let plan = NativeCombatPlan::Combat(CombatPlan {
                    element,
                    area: None,
                    hits: vec![hit.clone()],
                    cooldown_ms: None,
                    shared_cooldown: None,
                    reduce_all_spell_cooldowns_ms: 0,
                    block_armor: false,
                    use_weapon_charges: false,
                    weapon_missile: false,
                    dispel_paralysis_targets: vec![],
                    resolve_critical_and_fatal_once: false,
                });
                let attributes = baseline_attributes(actor);
                let mut target = player();
                target.install_equipped_element_protection(
                    kind,
                    Some(ReferenceRationalPercent {
                        numerator: protection,
                        denominator: 1,
                    }),
                );
                let mut owner = PreparedMagnitudeOwner {
                    resolved_attributes: attributes.resolved_for_policy(),
                    attributes,
                    selected_item_augments: vec![],
                    caster: player(),
                    selected_spell: None,
                    selected_focus_group: false,
                    now_ms: 1,
                    canonical_hex: vec![],
                    plan: plan.clone(),
                    intrinsic_weapon: None,
                    targets: vec![Target {
                        native_health_required: false,
                        native_health: None,
                        cruelty_drain: None,
                        source_id: 1,
                        actor,
                        atom: "target".into(),
                        owner: TargetOwner::Player(Box::new(target)),
                    }],
                    shared_extensions: None,
                    charm_critical: Vec::new(),
                    pvp_targets: vec![(actor, false)],
                    delayed_damage_percent: None,
                    wheel_positions: vec![],
                    wheel_link_echo: 0,
                    wheel_near: None,
                    wheel_masterless: vec![],
                    player_block_shielding: vec![(actor, 0)],
                    finished_player_damage: vec![],
                    resisted_pve_hit: false,
                    damage_components: vec![],
                };
                assert_eq!(
                    owner
                        .finish(&plan, &hit, &binding, &mut |min, _| min)
                        .expect("finished PvP damage"),
                    expected,
                    "{element:?}, protection {protection}"
                );
            }
        }
    }
}
