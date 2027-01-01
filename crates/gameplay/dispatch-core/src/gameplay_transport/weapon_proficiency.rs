//! Core part of `gameplay_transport::weapon_proficiency`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod cast_perks;
pub mod shaping;

use crate::content::ReferenceItemField;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_proficiency::ProficiencyDefinitions;
use crate::durability::character_proficiency::ResolvedProficiencyDefinition;
use oteryn_gameplay_content::content::ImportedShapingUnit;
use oteryn_gameplay_content::content::ImportedWeaponProficiencyBinding;
use oteryn_gameplay_content::content::ImportedWeaponProficiencyData;
use oteryn_gameplay_content::content::ProjectV2ExactRatio;
use oteryn_gameplay_content::content::ProjectV2ProficiencyPerk;
use oteryn_gameplay_content::content::ProjectV2ProficiencyThresholdClass;
use oteryn_gameplay_content::content::import_committed_weapon_proficiency_data;
use oteryn_gameplay_domain::domain::weapon_proficiency::ProficiencyKillContributor;
use oteryn_gameplay_domain::domain::weapon_proficiency::ProficiencyModifiedPerk;
use oteryn_gameplay_domain::domain::weapon_proficiency::ProficiencySelectionShape;
use oteryn_gameplay_domain::domain::weapon_proficiency::ProficiencyThresholdClass;
use oteryn_gameplay_domain::domain::weapon_proficiency::proficiency_kill_credit;
use oteryn_gameplay_domain::domain::weapon_proficiency::proficiency_modification_active;
use sha2::Digest;
use sha2::Sha256;
use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::sync::Arc;

fn weapon_display_name<'a>(
    native: &'a NativeGameplayState,
    key: &str,
    revision: &str,
    profile_name: &'a str,
) -> &'a str {
    // The pinned weapon catalogue retains the display casing and may prefix it
    // with the weapon class and hand count. Item metadata gives the actual name
    // when the profile label names a class or weapon family instead.
    let label = profile_name
        .split_once(' ')
        .filter(|(class, _)| {
            matches!(
                *class,
                "Sword" | "Club" | "Axe" | "Distance" | "Wand" | "Rod"
            )
        })
        .and_then(|(_, name)| {
            name.strip_prefix("1H ")
                .or_else(|| name.strip_prefix("2H "))
        })
        .or_else(|| profile_name.strip_prefix("Throw - "))
        .unwrap_or(profile_name);
    let item_name = native
        .item_policy(key, revision)
        .and_then(|policy| match &policy.record().semantics.presentation {
            ReferenceItemField::Known(presentation) => match &presentation.name {
                ReferenceItemField::Known(name) => Some(name.as_str()),
                _ => None,
            },
            _ => None,
        })
        .filter(|name| !name.is_empty());
    item_name
        .filter(|name| !name.eq_ignore_ascii_case(label))
        .unwrap_or(label)
}

/// Immutable production adapter over the promoted proficiency catalogue.
///
/// Construction validates the committed shards and bindings through the content importer.  The
/// durability writer therefore resolves requests against repository-owned content rather than
/// trusting definition identities or shapes supplied by a gameplay caller.
#[derive(Debug)]
pub struct ProductionProficiencyCatalogue {
    pub data: Arc<ImportedWeaponProficiencyData>,
    pub bindings: Arc<BTreeMap<String, ImportedWeaponProficiencyBinding>>,
    digest: [u8; 32],
    content_revision: String,
}

impl ProductionProficiencyCatalogue {
    pub fn browse_display_name<'a>(
        &'a self,
        native: &'a NativeGameplayState,
        key: &str,
        revision: &str,
    ) -> Option<&'a str> {
        let binding = self.data.bindings().get(key)?;
        let definition = self.data.definitions().get(&binding.profile_binding.key)?;
        Some(weapon_display_name(native, key, revision, &definition.name))
    }

    pub fn catalogue_page(
        &self,
        index: &oteryn_gameplay_content::content::item_ref::ItemDefinitionIndex,
        native: &NativeGameplayState,
        tracks: Option<&WeaponProficiencyDispatch>,
        offset: u32,
    ) -> Option<oteryn_protocol_oteryn::weapon_proficiency::ProficiencyCataloguePage> {
        use oteryn_protocol_oteryn::weapon_proficiency::{
            PROFICIENCY_CATALOGUE_PAGE_SIZE, ProficiencyCatalogueEntry, ProficiencyCatalogueLevel,
            ProficiencyCataloguePage,
        };
        let total = u32::try_from(self.bindings.len()).ok()?;
        if offset > total {
            return None;
        }
        let mut entries = Vec::new();
        for (key, binding) in self
            .bindings
            .iter()
            .skip(usize::try_from(offset).ok()?)
            .take(PROFICIENCY_CATALOGUE_PAGE_SIZE)
        {
            let resolved = self.resolved(key)?;
            let definition = self.data.definitions().get(&binding.profile_binding.key)?;
            let track = tracks.and_then(|tracks| tracks.track(key));
            let levels = definition
                .levels
                .iter()
                .enumerate()
                .map(|(level, data)| {
                    Some(ProficiencyCatalogueLevel {
                        selected: track
                            .and_then(|track| track.selections.get(level))
                            .copied()
                            .flatten(),
                        perks: data
                            .perks
                            .iter()
                            .map(|perk| {
                                serde_json::to_value(perk)
                                    .ok()
                                    .map(|value| proficiency_perk_description(&value))
                            })
                            .collect::<Option<Vec<_>>>()?,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            let item = index.revision(key).and_then(|revision| {
                index
                    .definition_ref("Item", key, revision)
                    .map(|reference| (revision, reference))
            });
            entries.push(ProficiencyCatalogueEntry {
                definition: item.map_or(0, |(_, reference)| reference.get()),
                weapon: key.clone(),
                name: item.map_or_else(
                    || definition.name.clone(),
                    |(revision, _)| {
                        weapon_display_name(native, key, revision, &definition.name).to_owned()
                    },
                ),
                experience: track.map_or(0, |track| track.progress),
                thresholds: *resolved.shape.track_shape().class().thresholds(),
                levels,
            });
        }
        Some(ProficiencyCataloguePage {
            offset,
            total,
            entries,
        })
    }

    /// Bind the immutable promoted catalogue to the admission's selected progression content.
    pub fn for_content(&self, content_revision: &str) -> Arc<Self> {
        Arc::new(Self {
            data: Arc::clone(&self.data),
            bindings: Arc::clone(&self.bindings),
            digest: self.digest,
            content_revision: content_revision.to_owned(),
        })
    }
    pub fn weapon_keys(&self) -> impl Iterator<Item = &str> {
        self.bindings.keys().map(String::as_str)
    }
    pub fn empty_track(&self, item_key: &str) -> Option<LiveProficiencyTrack> {
        let shape = self.resolved(item_key)?.shape;
        Some(LiveProficiencyTrack {
            shape,
            progress: 0,
            selections: vec![None; usize::from(shape.track_shape().perk_levels())],
            modifications: [None, None],
            effects: ProficiencyAttackEffects {
                denominator: 1,
                ..Default::default()
            },
        })
    }
    pub fn embedded() -> Option<Arc<Self>> {
        let data = import_committed_weapon_proficiency_data().ok()?;
        let bindings = data.effective_bindings().ok()?;
        let encoded = serde_json::to_vec(&data).ok()?;
        Some(Arc::new(Self {
            data: Arc::new(data),
            bindings: Arc::new(bindings),
            digest: Sha256::digest(encoded).into(),
            content_revision: "weapon-proficiency-progression-r1".to_owned(),
        }))
    }

    pub fn resolved(&self, item_key: &str) -> Option<ResolvedProficiencyDefinition> {
        let binding = self.bindings.get(item_key)?;
        let definition = self.data.definitions().get(&binding.profile_binding.key)?;
        let threshold = match binding.threshold_class {
            ProjectV2ProficiencyThresholdClass::Standard => ProficiencyThresholdClass::Standard,
            ProjectV2ProficiencyThresholdClass::Knight => ProficiencyThresholdClass::Knight,
            ProjectV2ProficiencyThresholdClass::Crossbow => ProficiencyThresholdClass::Crossbow,
        };
        let counts = definition
            .levels
            .iter()
            .map(|level| u8::try_from(level.perks.len()).ok())
            .collect::<Option<Vec<_>>>()?;
        Some(ResolvedProficiencyDefinition {
            canonical_item_key: binding.item.key.clone(),
            definition_key: definition.identity.key.clone(),
            definition_revision: definition.identity.revision.clone(),
            shape: ProficiencySelectionShape::new(threshold, &counts).ok()?,
        })
    }

    /// Resolve a retained durable track into the selected attack effects from the same promoted
    /// definition that supplied its shape. Unknown, locked or malformed selections fail closed.
    pub fn live_track(
        &self,
        stored: &crate::durability::character_proficiency::StoredProficiencyTrack,
    ) -> Option<LiveProficiencyTrack> {
        let resolved = self.resolved(stored.state.item_key())?;
        if stored.state.definition_key() != resolved.definition_key
            || stored.state.definition_revision() != resolved.definition_revision
        {
            return None;
        }
        let progress = u32::try_from(stored.state.progress()).ok()?;
        let selections = stored.state.selections().to_vec();
        let effects =
            self.attack_effects(&resolved, progress, &selections, &stored.modifications)?;
        Some(LiveProficiencyTrack {
            shape: resolved.shape,
            progress,
            selections,
            modifications: stored.modifications.clone(),
            effects,
        })
    }

    /// Recompute a live track's effects after its committed modification rows changed.
    pub fn refresh_effects(&self, item_key: &str, track: &mut LiveProficiencyTrack) -> Option<()> {
        let resolved = self.resolved(item_key)?;
        track.effects = self.attack_effects(
            &resolved,
            track.progress,
            &track.selections,
            &track.modifications,
        )?;
        Some(())
    }

    /// An active modification row replaces its level's selected perk for PROF-EFFECT-0
    /// with its shaped value; a row without a known value fails closed like a malformed
    /// selection. Shaped percentages are fractions of 100, the catalogue's are exact fractions.
    pub fn attack_effects(
        &self,
        resolved: &ResolvedProficiencyDefinition,
        progress: u32,
        selections: &[Option<u8>],
        modifications: &[Option<ProficiencyModifiedPerk>; 2],
    ) -> Option<ProficiencyAttackEffects> {
        let definition = self.data.definitions().get(&resolved.definition_key)?;
        let mut effects = ProficiencyAttackEffects {
            denominator: 1,
            ..Default::default()
        };
        let mut replaced = Vec::new();
        let mut shaped_bestiary_class = None;
        for (slot, row) in (1..).zip(modifications) {
            let Some(row) = row else { continue };
            if !proficiency_modification_active(resolved.shape, progress, selections, slot, row) {
                continue;
            }
            replaced.push(row.level);
            let (identity, unit, value) = shaping::modified_value(row, &resolved.definition_key)?;
            if matches!(identity, "defence" | "weapon_shield_defence") {
                if unit != ImportedShapingUnit::Points {
                    return None;
                }
                let points = proficiency_defense_points(ProjectV2ExactRatio {
                    numerator: value.numerator,
                    denominator: value.denominator,
                })?;
                let target = if identity == "defence" {
                    &mut effects.defense
                } else {
                    &mut effects.weapon_shield_modifier
                };
                *target = target.checked_add(points)?;
                continue;
            }
            let target = match identity {
                "alpha_strike_damage" => AttackFraction::Alpha,
                "omega_strike_damage" => AttackFraction::Omega,
                "boss_damage" => AttackFraction::Boss,
                _ if identity.starts_with("bestiary_class_damage:") => identity
                    .strip_prefix("bestiary_class_damage:")
                    .and_then(|suffix| suffix.split(':').next())
                    .and_then(|id| id.parse().ok())
                    .map(AttackFraction::Bestiary)?,
                _ => continue,
            };
            if unit != ImportedShapingUnit::Percent {
                return None;
            }
            let fraction = ProjectV2ExactRatio {
                numerator: value.numerator,
                denominator: value.denominator.checked_mul(100)?,
            };
            effects.add_fraction(fraction, target)?;
            if let AttackFraction::Bestiary(class_id) = target {
                shaped_bestiary_class = Some(class_id);
            }
        }
        for selected in resolved
            .shape
            .active_selections(progress, selections)
            .ok()?
        {
            if replaced.contains(&selected.level) {
                continue;
            }
            let perk = definition
                .levels
                .get(usize::from(selected.level))?
                .perks
                .get(usize::from(selected.perk_index))?;
            match perk {
                ProjectV2ProficiencyPerk::AttackDamage { value } => {
                    if value.denominator == 0 || value.numerator < 0 {
                        return None;
                    }
                    effects.flat_attack = effects
                        .flat_attack
                        .checked_add(value.numerator / i64::try_from(value.denominator).ok()?)?;
                }
                ProjectV2ProficiencyPerk::AttackRange { value } => {
                    let tiles = u8::try_from(proficiency_defense_points(*value)?).ok()?;
                    effects.attack_range = effects.attack_range.checked_add(tiles)?;
                }
                ProjectV2ProficiencyPerk::Defence { value } => {
                    effects.defense = effects
                        .defense
                        .checked_add(proficiency_defense_points(*value)?)?;
                }
                ProjectV2ProficiencyPerk::WeaponShieldDefence { value } => {
                    effects.weapon_shield_modifier = effects
                        .weapon_shield_modifier
                        .checked_add(proficiency_defense_points(*value)?)?;
                }
                ProjectV2ProficiencyPerk::AlphaStrikeDamage { value } => {
                    effects.add_fraction(*value, AttackFraction::Alpha)?;
                }
                ProjectV2ProficiencyPerk::OmegaStrikeDamage { value } => {
                    effects.add_fraction(*value, AttackFraction::Omega)?;
                }
                ProjectV2ProficiencyPerk::BestiaryClassDamage {
                    bestiary_class_id,
                    value,
                    ..
                } => effects.add_fraction(*value, AttackFraction::Bestiary(*bestiary_class_id))?,
                ProjectV2ProficiencyPerk::BossDamage { value } => {
                    effects.add_fraction(*value, AttackFraction::Boss)?;
                }
                _ => {}
            }
        }
        // Crystal applies shaped class selections after the ordinary tree.
        if let Some(class_id) = shaped_bestiary_class {
            effects.bestiary_class_id = class_id;
        }
        Some(effects)
    }
}

/// Preserve every promoted perk parameter in readable text, including exact ratios.
fn proficiency_perk_description(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(fields) => {
            if let (Some(numerator), Some(denominator)) =
                (fields.get("numerator"), fields.get("denominator"))
            {
                return format!("{numerator}/{denominator}");
            }
            let kind = fields
                .get("kind")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .replace('_', " ");
            let details = fields
                .iter()
                .filter(|(key, _)| key.as_str() != "kind")
                .map(|(key, value)| {
                    format!(
                        "{}: {}",
                        key.replace('_', " "),
                        proficiency_perk_description(value)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            if kind.is_empty() {
                details
            } else {
                format!("{kind} ({details})")
            }
        }
        serde_json::Value::String(text) => text.replace('_', " "),
        other => other.to_string(),
    }
}

impl ProficiencyDefinitions for ProductionProficiencyCatalogue {
    fn content_revision(&self) -> &str {
        &self.content_revision
    }

    fn digest(&self) -> [u8; 32] {
        self.digest
    }

    fn active_weapon_count(&self) -> usize {
        self.bindings.len()
    }

    fn resolve_weapon(&self, item_key: &str) -> Option<ResolvedProficiencyDefinition> {
        self.resolved(item_key)
    }

    fn retained_definition(
        &self,
        item_key: &str,
        definition_key: &str,
        revision: &str,
    ) -> Option<ProficiencySelectionShape> {
        let resolved = self.resolved(item_key)?;
        (resolved.definition_key == definition_key && resolved.definition_revision == revision)
            .then_some(resolved.shape)
    }
}

/// Exact aggregate of selected perks read by the existing combat/stat stages.
/// Fractions use one denominator and are summed before rounding each damage component.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProficiencyAttackEffects {
    pub flat_attack: i64,
    /// Tiles added to the shoot range.
    pub attack_range: u8,
    /// Flat selected proficiency inputs required by player mitigation.
    pub defense: i32,
    pub weapon_shield_modifier: i32,
    pub damage_numerator: i64,
    pub denominator: i64,
    pub alpha_numerator: i64,
    pub omega_numerator: i64,
    pub bestiary_class_id: u16,
    pub bestiary_numerator: i64,
    pub boss_numerator: i64,
}

#[derive(Debug, Clone, Copy)]
pub enum AttackFraction {
    Alpha,
    Omega,
    Bestiary(u16),
    Boss,
}

fn proficiency_defense_points(value: ProjectV2ExactRatio) -> Option<i32> {
    let denominator = i64::try_from(value.denominator).ok()?;
    if denominator <= 0 || value.numerator < 0 {
        return None;
    }
    i32::try_from(value.numerator / denominator).ok()
}

impl ProficiencyAttackEffects {
    fn add_fraction(&mut self, value: ProjectV2ExactRatio, target: AttackFraction) -> Option<()> {
        let denominator = i64::try_from(value.denominator).ok()?;
        if denominator <= 0 || value.numerator < 0 {
            return None;
        }
        let common = self.denominator.checked_mul(denominator)?;
        self.damage_numerator = self.damage_numerator.checked_mul(denominator)?;
        self.alpha_numerator = self.alpha_numerator.checked_mul(denominator)?;
        self.omega_numerator = self.omega_numerator.checked_mul(denominator)?;
        self.bestiary_numerator = self.bestiary_numerator.checked_mul(denominator)?;
        self.boss_numerator = self.boss_numerator.checked_mul(denominator)?;
        let scaled = value.numerator.checked_mul(self.denominator)?;
        match target {
            AttackFraction::Alpha => {
                self.alpha_numerator = self.alpha_numerator.checked_add(scaled)?
            }
            AttackFraction::Omega => {
                self.omega_numerator = self.omega_numerator.checked_add(scaled)?
            }
            AttackFraction::Bestiary(class_id) => {
                // Crystal sums the percentages and uses the last selected class.
                self.bestiary_class_id = class_id;
                self.bestiary_numerator = self.bestiary_numerator.checked_add(scaled)?;
            }
            AttackFraction::Boss => {
                self.boss_numerator = self.boss_numerator.checked_add(scaled)?
            }
        }
        self.denominator = common;
        Some(())
    }

    pub(super) fn apply_percent(
        self,
        base_damage: i64,
        target_health: u64,
        target_max_health: u64,
    ) -> i64 {
        if base_damage <= 0 || target_max_health == 0 {
            return base_damage;
        }
        let scaled_health = u128::from(target_health) * 100;
        let max_health = u128::from(target_max_health);
        let mut numerator = self.damage_numerator;
        if scaled_health > max_health * 95 {
            numerator = numerator.saturating_add(self.alpha_numerator);
        }
        if scaled_health < max_health * 30 {
            numerator = numerator.saturating_add(self.omega_numerator);
        }
        base_damage
            .saturating_add(base_damage.saturating_mul(numerator) / self.denominator)
            .max(0)
    }

    pub fn apply_target_percent(
        self,
        base_damage: i64,
        target_health: u64,
        target_max_health: u64,
        bestiary_class_id: Option<u16>,
        boss_or_forged: bool,
    ) -> i64 {
        if base_damage <= 0 || self.denominator <= 0 || target_max_health == 0 {
            return base_damage;
        }
        // Crystal applies ceil to negative damage after blocking (game.cpp:7285).
        let add_bonus = |value: i64, numerator: i64| {
            value.saturating_add(value.saturating_mul(numerator) / self.denominator)
        };
        let mut damage = base_damage;
        if bestiary_class_id == Some(self.bestiary_class_id) && self.bestiary_class_id != 0 {
            damage = add_bonus(damage, self.bestiary_numerator);
        }
        if boss_or_forged {
            damage = add_bonus(damage, self.boss_numerator);
        }
        self.apply_percent(damage, target_health, target_max_health)
    }

    fn valid(self) -> bool {
        self.denominator > 0
            && self.damage_numerator >= 0
            && self.alpha_numerator >= 0
            && self.omega_numerator >= 0
            && self.bestiary_numerator >= 0
            && self.boss_numerator >= 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveProficiencyTrack {
    pub shape: ProficiencySelectionShape,
    pub progress: u32,
    pub selections: Vec<Option<u8>>,
    /// Committed modification rows by slot (index 0 is slot 1).
    pub modifications: [Option<ProficiencyModifiedPerk>; 2],
    pub effects: ProficiencyAttackEffects,
}

/// Session-local state. `seen_deaths` implements PROF-EFFECT0-RL-01; both it and
/// uncheckpointed progress disappear on restart by design. `modification_cap` is the session's
/// `PROF1B-RL-03` window.
#[derive(Debug, Default)]
pub struct WeaponProficiencyDispatch {
    pub tracks: BTreeMap<String, LiveProficiencyTrack>,
    pub pending_progress: BTreeMap<String, u32>,
    pub dirty_since: Option<u64>,
    pub checkpoint: Option<super::proficiency_checkpoint::ProficiencyCheckpoint>,
    pub modification_cap:
        oteryn_gameplay_domain::domain::weapon_proficiency::ProficiencyModificationRateCap,
    pub seen_deaths: VecDeque<[u8; 16]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KillDispatch<'a> {
    pub death_occurrence: [u8; 16],
    pub death_at_ms: u64,
    pub creature_is_summon: bool,
    pub points: Option<u32>,
    pub contributor: ProficiencyKillContributor<'a>,
}

impl WeaponProficiencyDispatch {
    /// Refresh committed values while retaining this session's uncheckpointed delta.
    pub fn install_track(&mut self, item_key: impl Into<String>, mut track: LiveProficiencyTrack) {
        let item_key = item_key.into();
        // Until reconciliation acknowledges a retained receipt, a durable refresh may already
        // contain its delta. Keep the live predecessor rather than adding that delta twice.
        if self.checkpoint.is_some() && self.tracks.contains_key(&item_key) {
            return;
        }
        let pending = self.pending_progress.get(&item_key).copied().unwrap_or(0);
        if let Some(existing) = self.tracks.get(&item_key) {
            track.progress = track
                .progress
                .max(existing.progress.saturating_sub(pending));
        }
        if let Some(delta) = self.pending_progress.get(&item_key) {
            track.progress = track.shape.track_shape().credited(track.progress, *delta);
        }
        self.tracks.insert(item_key, track);
    }

    pub fn track(&self, item_key: &str) -> Option<&LiveProficiencyTrack> {
        self.tracks.get(item_key)
    }

    /// Death-dispatch entry point. Duplicate occurrences and absent tracks are no-ops.
    pub fn dispatch_kill(&mut self, input: KillDispatch<'_>) -> Option<u32> {
        if self.seen_deaths.contains(&input.death_occurrence) {
            return None;
        }
        let credit = proficiency_kill_credit(
            input.death_at_ms,
            input.creature_is_summon,
            input.points,
            input.contributor,
        )?;
        let track = self.tracks.get_mut(credit.weapon_item_key)?;
        // PROFEFF0-RL-01 retains the latest 64 occurrences in arrival order.
        if self.seen_deaths.len() == 64 {
            self.seen_deaths.pop_front();
        }
        self.seen_deaths.push_back(input.death_occurrence);
        let before = track.progress;
        track.progress = track
            .shape
            .track_shape()
            .credited(track.progress, credit.points);
        let delta = track.progress - before;
        if delta != 0 {
            self.dirty_since
                .get_or_insert(input.death_at_ms.saturating_mul(1000));
            let pending = self
                .pending_progress
                .entry(credit.weapon_item_key.to_owned())
                .or_default();
            *pending = pending.saturating_add(delta);
        }
        Some(track.progress)
    }

    /// Project selected bonuses through the standalone proficiency interface.
    /// Live swings resolve flat attack points before rolling their damage.
    pub fn dispatch_attack(
        &self,
        equipped_weapon_item_key: &str,
        base_damage: i64,
        target_health: u64,
        target_max_health: u64,
    ) -> i64 {
        self.active_attack_effects(equipped_weapon_item_key)
            .map_or(base_damage, |effects| {
                let damage = effects.apply_percent(base_damage, target_health, target_max_health);
                if base_damage > 0 && target_max_health > 0 {
                    damage.saturating_add(effects.flat_attack)
                } else {
                    damage
                }
            })
    }

    pub fn active_attack_effects(&self, item_key: &str) -> Option<ProficiencyAttackEffects> {
        let track = self.tracks.get(item_key)?;
        let has_active_selection = track
            .shape
            .active_selections(track.progress, &track.selections)
            .is_ok_and(|selections| !selections.is_empty());
        (has_active_selection && track.effects.valid()).then_some(track.effects)
    }
}

/// The death/session binding makes retrying a kill unable to reroll the bonus.
pub fn daily_proficiency_points(points: Option<u32>, streak: u32, roll: u8) -> Option<u32> {
    let points = points?;
    if roll < oteryn_gameplay_progression::daily_reward::proficiency_bonus_chance(streak) {
        points.checked_mul(2)
    } else {
        Some(points)
    }
}
