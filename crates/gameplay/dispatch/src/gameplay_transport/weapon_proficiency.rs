//! PROF-EFFECT-0 native attack/death dispatch owner.
//!
//! The caller freezes the equipped weapon and contributor timestamps with the lethal commit.
//! This owner deduplicates death occurrences, accrues the existing durable track shape, and
//! applies selected attack perks before damage is handed to the combat owner. An active
//! modification row (P08) replaces its level's selected perk with its shaped value.
//! Checkpoints serialize this state through the existing Character proficiency writer.

use std::sync::Arc;

use crate::durability::character_proficiency::ProficiencyDefinitions;
#[cfg(test)]
use oteryn_gameplay_content::content::ProjectV2ProficiencyPerk;
#[cfg(test)]
use oteryn_gameplay_domain::domain::weapon_proficiency::{
    ProficiencyKillContributor, ProficiencyModifiedPerk, ProficiencySelectionShape,
    ProficiencyThresholdClass,
};

#[path = "weapon_proficiency_cast.rs"]
mod cast_perks;
#[path = "weapon_proficiency_shaping.rs"]
pub(super) mod shaping;
use super::task_board::host::ClockCheckpointError;
pub use shaping::ProductionProficiencyShaping;

<<<<<<< ours
impl super::task_board::host::ComposedFreshAdmission<'_, '_, '_> {
||||||| base
impl super::ComposedFreshAdmission<'_, '_, '_> {
=======
pub use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency::{
    KillDispatch, LiveProficiencyTrack, ProductionProficiencyCatalogue, ProficiencyAttackEffects,
    WeaponProficiencyDispatch,
};

impl super::ComposedFreshAdmission<'_, '_, '_> {
>>>>>>> incoming
    /// Equipment-owner reads initialise committed tracks even if the player never attacks.
    pub(super) async fn load_proficiency_equipment(
        &self,
        session: crate::foundation::GameSessionId,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
    ) -> Result<(), ClockCheckpointError> {
        let Some(catalogue) = &self.proficiency_catalogue else {
            return Ok(());
        };
        let character = crate::domain::CharacterId::from_bytes(equipment.character)
            .map_err(|_| ClockCheckpointError::rejected("proficiency character"))?;
        let (tracks, _) = self
            .root
            .read_character_proficiency_with_definitions(
                self.character,
                character,
                None,
                Arc::clone(catalogue) as Arc<dyn ProficiencyDefinitions>,
            )
            .await
            .map_err(ClockCheckpointError::Proficiency)?;
        let mut states = self
            .states
            .proficiencies
            .lock()
            .map_err(|_| ClockCheckpointError::rejected("proficiency owner"))?;
        let owner = states.entry(session).or_default();
        for stored in tracks {
            if let Some(track) = catalogue.live_track(&stored) {
                owner.install_track(stored.state.item_key(), track);
            }
        }
        Ok(())
    }

    /// Read selected defence effects from the same session track installed by the
    /// existing equipment owner; absence of an equipped proficiency is a known zero.
    pub(super) fn equipped_proficiency_defense(
        &self,
        session: crate::foundation::GameSessionId,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
    ) -> Option<(Option<String>, i32, i32)> {
        let Some(catalogue) = &self.proficiency_catalogue else {
            return Some((None, 0, 0));
        };
        let key = equipment
            .items
            .iter()
            .filter(|item| matches!(item.slot, 5 | 6 | 10))
            .find_map(|item| {
                catalogue
                    .resolve_weapon(&item.definition.production_key)
                    .map(|resolved| resolved.canonical_item_key)
            });
        let Some(key) = key else {
            return Some((None, 0, 0));
        };
        let states = self.states.proficiencies.lock().ok()?;
        let effects = states.get(&session)?.track(&key)?.effects;
        Some((Some(key), effects.defense, effects.weapon_shield_modifier))
    }

    /// A committed selection or shaping row changes the next incoming hit too.
    /// The Player owner checks that this is still the equipped weapon identity.
    pub(super) async fn refresh_equipped_proficiency_defense(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        item_key: &str,
    ) -> Option<()> {
        let effects = {
            let states = self.states.proficiencies.lock().ok()?;
            states.get(&session)?.track(item_key)?.effects
        };
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        states
            .get_mut(&runtime, actor, session)?
            .refresh_wheel_proficiency(item_key, effects.defense, effects.weapon_shield_modifier);
        Some(())
    }

    /// The caller holds the spell lane and runtime, just as for other equipment effects.
    /// Death capture consumes this owner projection independently of the swing cache.
    pub(super) async fn install_proficiency_equipment(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
    ) -> Option<()> {
        let Some(catalogue) = &self.proficiency_catalogue else {
            return Some(());
        };
        if runtime
            .bound_attacker_lease(actor, session)
            .ok()?
            .character_id()
            .as_bytes()
            != &equipment.character
            || equipment.content_digest != runtime.content_pin().server_artifact_digest()
        {
            return None;
        }
        self.install_verified_proficiency_equipment(actor, session, equipment, catalogue)
            .await
    }

    pub(in crate::gameplay_transport) async fn install_house_proficiency_equipment(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
    ) -> Option<()> {
        let house = runtime.house_actor_state(actor, session).ok()?;
        if fence.game_session_id != session
            || house.scope != fence.runtime_scope
            || house.generation != fence.scope_ownership_generation
            || house.lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || house.lease.generation() != fence.character_lease_generation
            || fence.character_id.as_bytes() != &equipment.character
            || equipment.content_digest != runtime.content_pin().server_artifact_digest()
        {
            return None;
        }
        let Some(catalogue) = &self.proficiency_catalogue else {
            return Some(());
        };
        self.install_verified_proficiency_equipment(actor, session, equipment, catalogue)
            .await
    }

    async fn install_verified_proficiency_equipment(
        &self,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        equipment: &crate::durability::character_equipment::EquipmentSnapshot,
        catalogue: &ProductionProficiencyCatalogue,
    ) -> Option<()> {
        let key = equipment
            .items
            .iter()
            .filter(|item| matches!(item.slot, 5 | 6 | 10))
            .find_map(|item| {
                catalogue
                    .resolve_weapon(&item.definition.production_key)
                    .map(|resolved| resolved.canonical_item_key)
            });
        {
            let mut states = self.states.proficiencies.lock().ok()?;
            let owner = states.entry(session).or_default();
            if let Some(key) = &key
                && owner.track(key).is_none()
            {
                owner.install_track(key, catalogue.empty_track(key)?);
            }
        }
        self.states
            .attack
            .lock()
            .await
            .kills()
            .proficiency_equipment(actor, session, equipment.revision, key.as_deref());
        Some(())
    }
}

<<<<<<< ours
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
    data: Arc<ImportedWeaponProficiencyData>,
    bindings: Arc<BTreeMap<String, ImportedWeaponProficiencyBinding>>,
    digest: [u8; 32],
    content_revision: String,
}

impl ProductionProficiencyCatalogue {
    pub(super) fn browse_display_name<'a>(
        &'a self,
        native: &'a NativeGameplayState,
        key: &str,
        revision: &str,
    ) -> Option<&'a str> {
        let binding = self.data.bindings().get(key)?;
        let definition = self.data.definitions().get(&binding.profile_binding.key)?;
        Some(weapon_display_name(native, key, revision, &definition.name))
    }

    pub(super) fn catalogue_page(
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
    pub(super) fn for_content(&self, content_revision: &str) -> Arc<Self> {
        Arc::new(Self {
            data: Arc::clone(&self.data),
            bindings: Arc::clone(&self.bindings),
            digest: self.digest,
            content_revision: content_revision.to_owned(),
        })
    }
    pub(super) fn weapon_keys(&self) -> impl Iterator<Item = &str> {
        self.bindings.keys().map(String::as_str)
    }
    pub(super) fn empty_track(&self, item_key: &str) -> Option<LiveProficiencyTrack> {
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

    fn resolved(&self, item_key: &str) -> Option<ResolvedProficiencyDefinition> {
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
    pub(super) fn refresh_effects(
        &self,
        item_key: &str,
        track: &mut LiveProficiencyTrack,
    ) -> Option<()> {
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
    fn attack_effects(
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
enum AttackFraction {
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

    pub(super) fn apply_target_percent(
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
    pub(super) tracks: BTreeMap<String, LiveProficiencyTrack>,
    pub(super) pending_progress: BTreeMap<String, u32>,
    pub(super) dirty_since: Option<u64>,
    pub(super) checkpoint: Option<super::task_board::host::ProficiencyCheckpoint>,
    pub(super) modification_cap:
        oteryn_gameplay_domain::domain::weapon_proficiency::ProficiencyModificationRateCap,
    seen_deaths: VecDeque<[u8; 16]>,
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

    pub(super) fn active_attack_effects(&self, item_key: &str) -> Option<ProficiencyAttackEffects> {
        let track = self.tracks.get(item_key)?;
        let has_active_selection = track
            .shape
            .active_selections(track.progress, &track.selections)
            .is_ok_and(|selections| !selections.is_empty());
        (has_active_selection && track.effects.valid()).then_some(track.effects)
    }
}

||||||| base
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
    data: Arc<ImportedWeaponProficiencyData>,
    bindings: Arc<BTreeMap<String, ImportedWeaponProficiencyBinding>>,
    digest: [u8; 32],
    content_revision: String,
}

impl ProductionProficiencyCatalogue {
    pub(super) fn browse_display_name<'a>(
        &'a self,
        native: &'a NativeGameplayState,
        key: &str,
        revision: &str,
    ) -> Option<&'a str> {
        let binding = self.data.bindings().get(key)?;
        let definition = self.data.definitions().get(&binding.profile_binding.key)?;
        Some(weapon_display_name(native, key, revision, &definition.name))
    }

    pub(super) fn catalogue_page(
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
    pub(super) fn for_content(&self, content_revision: &str) -> Arc<Self> {
        Arc::new(Self {
            data: Arc::clone(&self.data),
            bindings: Arc::clone(&self.bindings),
            digest: self.digest,
            content_revision: content_revision.to_owned(),
        })
    }
    pub(super) fn weapon_keys(&self) -> impl Iterator<Item = &str> {
        self.bindings.keys().map(String::as_str)
    }
    pub(super) fn empty_track(&self, item_key: &str) -> Option<LiveProficiencyTrack> {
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

    fn resolved(&self, item_key: &str) -> Option<ResolvedProficiencyDefinition> {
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
    pub(super) fn refresh_effects(
        &self,
        item_key: &str,
        track: &mut LiveProficiencyTrack,
    ) -> Option<()> {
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
    fn attack_effects(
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
enum AttackFraction {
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

    pub(super) fn apply_target_percent(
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
    pub(super) tracks: BTreeMap<String, LiveProficiencyTrack>,
    pub(super) pending_progress: BTreeMap<String, u32>,
    pub(super) dirty_since: Option<u64>,
    pub(super) checkpoint: Option<super::proficiency_checkpoint::ProficiencyCheckpoint>,
    pub(super) modification_cap:
        oteryn_gameplay_domain::domain::weapon_proficiency::ProficiencyModificationRateCap,
    seen_deaths: VecDeque<[u8; 16]>,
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

    pub(super) fn active_attack_effects(&self, item_key: &str) -> Option<ProficiencyAttackEffects> {
        let track = self.tracks.get(item_key)?;
        let has_active_selection = track
            .shape
            .active_selections(track.progress, &track.selections)
            .is_ok_and(|selections| !selections.is_empty());
        (has_active_selection && track.effects.valid()).then_some(track.effects)
    }
}

=======
>>>>>>> incoming
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used, reason = "test fixtures require valid tracks")]
#[path = "weapon_proficiency_refresh_tests.rs"]
mod refresh_tests;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use oteryn_gameplay_domain::domain::weapon_proficiency::ProficiencyThresholdClass;

    fn track() -> LiveProficiencyTrack {
        LiveProficiencyTrack {
            shape: ProficiencySelectionShape::new(
                ProficiencyThresholdClass::Standard,
                &[1, 1, 1, 1, 1, 1, 1],
            )
            .expect("shape"),
            progress: 1_750,
            selections: vec![Some(0), None, None, None, None, None, None],
            modifications: [None, None],
            effects: ProficiencyAttackEffects {
                flat_attack: 2,
                damage_numerator: 5,
                denominator: 100,
                alpha_numerator: 10,
                omega_numerator: 20,
                // This attack-only fixture selects no mitigation proficiency.
                defense: 0,
                weapon_shield_modifier: 0,
                ..Default::default()
            },
        }
    }

    #[test]
    fn selected_source_defense_perks_reach_mitigation_projection_and_clear() {
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("committed catalogue");
        let mut seen = [false; 2];
        for binding in catalogue.bindings.values() {
            let resolved = catalogue
                .resolved(&binding.item.key)
                .expect("source binding");
            let definition = &catalogue.data.definitions()[&resolved.definition_key];
            for (level, row) in definition.levels.iter().enumerate() {
                for (index, perk) in row.perks.iter().enumerate() {
                    let (kind, value) = match perk {
                        ProjectV2ProficiencyPerk::Defence { value } => (0, value),
                        ProjectV2ProficiencyPerk::WeaponShieldDefence { value } => (1, value),
                        _ => continue,
                    };
                    if seen[kind] {
                        continue;
                    }
                    let mut selections = vec![None; definition.levels.len()];
                    selections[level] = Some(u8::try_from(index).expect("bounded index"));
                    let effects = catalogue
                        .attack_effects(&resolved, u32::MAX, &selections, &[None, None])
                        .expect("selected source perk");
                    let expected = i32::try_from(
                        value.numerator / i64::try_from(value.denominator).expect("denominator"),
                    )
                    .expect("flat points");
                    assert_eq!(
                        [effects.defense, effects.weapon_shield_modifier][kind],
                        expected
                    );
                    selections[level] = None;
                    let cleared = catalogue
                        .attack_effects(&resolved, u32::MAX, &selections, &[None, None])
                        .expect("cleared selection");
                    assert_eq!((cleared.defense, cleared.weapon_shield_modifier), (0, 0));
                    seen[kind] = true;
                }
            }
            if seen == [true, true] {
                break;
            }
        }
        assert_eq!(
            seen,
            [true, true],
            "both primary-source point kinds are exercised"
        );
    }

    #[test]
    fn production_catalogue_resolves_promoted_weapon_for_durable_writer() {
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("committed catalogue");
        let binding = catalogue.bindings.values().next().expect("binding");
        let resolved = catalogue
            .resolve_weapon(&binding.item.key)
            .expect("promoted definition");
        assert_eq!(resolved.canonical_item_key, binding.item.key);
        assert_eq!(
            catalogue.retained_definition(
                &resolved.canonical_item_key,
                &resolved.definition_key,
                &resolved.definition_revision,
            ),
            Some(resolved.shape)
        );
    }

    #[test]
    fn ink_sword_gains_proficiency_credit() {
        use crate::domain::weapon_proficiency::{
            CreatureDifficulty, CreatureInfluence, creature_points,
        };

        const INK_SWORD: &str = "oteryn:item.tibia.i51666";
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("committed catalogue");
        let mut owner = WeaponProficiencyDispatch::default();
        let track = catalogue.empty_track(INK_SWORD);
        let death = KillDispatch {
            death_occurrence: [1; 16],
            death_at_ms: 1,
            creature_is_summon: false,
            points: creature_points(CreatureDifficulty::Trivial, CreatureInfluence::Stacks(0)).ok(),
            contributor: ProficiencyKillContributor {
                character_in_channel: true,
                last_damage_at_ms: 1,
                equipped_weapon_item_key: Some(INK_SWORD),
                weapon_has_promoted_proficiency: track.is_some(),
            },
        };
        if let Some(track) = track {
            owner.install_track(INK_SWORD, track);
        }
        assert_eq!(owner.dispatch_kill(death), Some(30));
        assert_eq!(owner.dispatch_kill(death), None);
        assert_eq!(
            owner.track(INK_SWORD).expect("Ink Sword track").progress,
            30
        );
    }

    #[test]
    fn promoted_selected_attack_perk_reaches_live_dispatch() {
        use crate::domain::CharacterRevision;
        use crate::durability::character_proficiency::{
            DurableProficiencyState, StoredProficiencyTrack,
        };

        let catalogue = ProductionProficiencyCatalogue::embedded().expect("committed catalogue");
        let stored = StoredProficiencyTrack {
            state: DurableProficiencyState::new(
                "oteryn:item.tibia.i43864",
                "oteryn:proficiency.tibia.p6",
                "definition-r1",
                2_000_000,
                vec![None, None, None, None, Some(2), None, None],
            )
            .expect("durable track"),
            committed_character_revision: CharacterRevision::new(7).expect("revision"),
            last_proficiency_occurrence_id: [0; 16],
            modifications: [None, None],
        };
        let live = catalogue.live_track(&stored).expect("resolved live track");
        assert_eq!(live.effects.flat_attack, 1);
        let mut owner = WeaponProficiencyDispatch::default();
        owner.install_track(stored.state.item_key(), live);
        assert_eq!(
            owner.dispatch_attack(stored.state.item_key(), 100, 50, 100),
            101
        );
    }

    #[test]
    fn an_active_modification_replaces_its_level_perk_in_attack_damage() {
        use crate::domain::CharacterRevision;
        use crate::durability::character_proficiency::{
            DurableProficiencyState, StoredProficiencyTrack,
        };
        use oteryn_gameplay_domain::domain::weapon_proficiency::PROFICIENCY_FIRST_MODIFICATION_LEVEL;

        const SWORD: &str = "oteryn:item.tibia.i3264";
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("committed catalogue");
        let resolved = catalogue.resolve_weapon(SWORD).expect("sword definition");
        let shape = resolved.shape.track_shape();
        let progress = (1..=u32::MAX / 2)
            .map(|step| step * 50)
            .find(|progress| shape.level(*progress) >= PROFICIENCY_FIRST_MODIFICATION_LEVEL)
            .expect("first modification level");
        let mut selections = vec![None; usize::from(shape.perk_levels())];
        selections[0] = Some(0);
        let stored = |modification: Option<ProficiencyModifiedPerk>| StoredProficiencyTrack {
            state: DurableProficiencyState::new(
                SWORD,
                &resolved.definition_key,
                &resolved.definition_revision,
                u64::from(progress),
                selections.clone(),
            )
            .expect("durable track"),
            committed_character_revision: CharacterRevision::new(7).expect("revision"),
            last_proficiency_occurrence_id: [0; 16],
            modifications: [modification, None],
        };
        // Pool entry 0 is Alpha Strike Extra Damage: 2% at rank 0, 10% at rank 10 (shaping.json).
        let row = |rank| ProficiencyModifiedPerk {
            level: 0,
            shaping_key: resolved
                .definition_key
                .replace("oteryn:proficiency.", "oteryn:proficiency-shaping."),
            shaping_revision: "shaping-r2".to_owned(),
            entry_index: 0,
            rank,
            pending_offer: None,
        };
        let damage = |modification, health| {
            let mut owner = WeaponProficiencyDispatch::default();
            let track = catalogue
                .live_track(&stored(modification))
                .expect("live track");
            owner.install_track(SWORD, track);
            owner.dispatch_attack(SWORD, 100, health, 100)
        };
        let selected = (damage(None, 100), damage(None, 50));
        assert_eq!(
            (damage(Some(row(10)), 100), damage(Some(row(10)), 50)),
            (110, 100)
        );
        assert_eq!(damage(Some(row(0)), 100), 102);
        assert_eq!(damage(Some(row(5)), 100), 106);
        assert_ne!(selected, (110, 100));
        // A row of another revision has no known value: fail closed.
        let mut retired = row(10);
        retired.shaping_revision = "shaping-r0".to_owned();
        assert!(catalogue.live_track(&stored(Some(retired))).is_none());
        // A modified level without its selection is stored and inactive.
        let mut unselected = stored(Some(row(10)));
        unselected.state = DurableProficiencyState::new(
            SWORD,
            &resolved.definition_key,
            &resolved.definition_revision,
            u64::from(progress),
            vec![None; usize::from(shape.perk_levels())],
        )
        .expect("unselected track");
        let mut owner = WeaponProficiencyDispatch::default();
        owner.install_track(
            SWORD,
            catalogue.live_track(&unselected).expect("live track"),
        );
        assert_eq!(owner.dispatch_attack(SWORD, 100, 100, 100), 100);
    }

    #[test]
    fn real_kill_dispatch_credits_every_recent_contributor_full_points_once() {
        let mut first = WeaponProficiencyDispatch::default();
        let mut party_peer = WeaponProficiencyDispatch::default();
        first.install_track("weapon", track());
        party_peer.install_track("weapon", track());
        let input = |last_damage_at_ms| KillDispatch {
            death_occurrence: [7; 16],
            death_at_ms: 400_000,
            creature_is_summon: false,
            points: Some(100),
            contributor: ProficiencyKillContributor {
                character_in_channel: true,
                last_damage_at_ms,
                equipped_weapon_item_key: Some("weapon"),
                weapon_has_promoted_proficiency: true,
            },
        };
        assert_eq!(first.dispatch_kill(input(399_999)), Some(1_850));
        assert_eq!(party_peer.dispatch_kill(input(100_000)), Some(1_850));
        assert_eq!(first.dispatch_kill(input(399_999)), None);
        assert_eq!(first.track("weapon").expect("track").progress, 1_850);
    }

    #[test]
    fn real_attack_dispatch_applies_selected_threshold_effects_once() {
        let mut owner = WeaponProficiencyDispatch::default();
        owner.install_track("weapon", track());
        assert_eq!(owner.dispatch_attack("weapon", 100, 96, 100), 117);
        assert_eq!(owner.dispatch_attack("weapon", 100, 95, 100), 107);
        assert_eq!(owner.dispatch_attack("weapon", 100, 29, 100), 127);
        assert_eq!(owner.dispatch_attack("weapon", 100, 30, 100), 107);
        assert_eq!(owner.dispatch_attack("weapon", 100, 95, 101), 107);
        assert_eq!(owner.dispatch_attack("weapon", 100, 96, 101), 117);
        assert_eq!(owner.dispatch_attack("weapon", 100, 30, 101), 127);
    }

    #[test]
    fn real_attack_dispatch_floors_each_strike_component() {
        let mut track = track();
        track.effects.damage_numerator = 0;
        track.effects.flat_attack = 0;
        let mut owner = WeaponProficiencyDispatch::default();
        owner.install_track("weapon", track);
        let components =
            |health| [9, 19].map(|damage| owner.dispatch_attack("weapon", damage, health, 100));
        assert_eq!(components(96), [9, 20]);
        assert_eq!(components(95), [9, 19]);
        assert_eq!(components(29), [10, 22]);
        assert_eq!(components(30), [9, 19]);
    }

    #[test]
    fn bestiary_and_boss_damage_only_apply_to_matching_targets() {
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("catalogue");
        let effects = |key: &str, level: usize, perk| {
            let mut track = catalogue.empty_track(key).expect("track");
            track.progress = track.shape.track_shape().final_progress();
            track.selections[level] = Some(perk);
            catalogue.refresh_effects(key, &mut track).expect("effects");
            track.effects
        };
        let bestiary = effects("oteryn:item.tibia.i7408", 3, 0);
        assert_eq!(bestiary.bestiary_class_id, 6);
        assert_eq!(
            bestiary.apply_target_percent(101, 100, 100, Some(6), false),
            103
        );
        assert_eq!(
            bestiary.apply_target_percent(101, 100, 100, Some(5), false),
            101
        );
        let boss = effects("oteryn:item.tibia.i27449", 2, 0);
        assert_eq!(boss.apply_target_percent(101, 100, 100, None, true), 104);
        assert_eq!(boss.apply_target_percent(101, 100, 100, None, false), 101);
    }

    #[test]
    fn multiple_bestiary_selections_accumulate_on_crystals_last_class() {
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("catalogue");
        let key = "oteryn:item.tibia.i47371";
        let mut track = catalogue.empty_track(key).expect("track");
        track.progress = track.shape.track_shape().final_progress();
        track.selections[2] = Some(1);
        track.selections[4] = Some(2);

        catalogue.refresh_effects(key, &mut track).expect("effects");
        assert_eq!(
            track
                .effects
                .apply_target_percent(101, 100, 100, Some(2), false),
            101
        );
        assert_eq!(
            track
                .effects
                .apply_target_percent(101, 100, 100, Some(5), false),
            107
        );
    }
}
