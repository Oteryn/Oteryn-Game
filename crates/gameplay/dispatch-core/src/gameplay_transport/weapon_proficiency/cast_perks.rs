//! Core part of `gameplay_transport::weapon_proficiency::cast_perks`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::spell::SpellDefinition;
use oteryn_gameplay_content::content::item_spell_augments::ItemSpellAugment;
use oteryn_gameplay_content::content::item_spell_augments::ItemSpellAugmentKind as K;
use oteryn_gameplay_content::content::proficiency_perk_identity;

#[derive(Default)]
pub struct CastPerks {
    pub skills: [u32; 8],
    pub augments: Vec<ItemSpellAugment>,
}

impl CastPerks {
    /// Read-only projection of the same selected rewards installed on an actual cast.
    pub fn spell_augments(&self) -> &[ItemSpellAugment] {
        &self.augments
    }

    fn add(
        &mut self,
        identity: &str,
        value: ProjectV2ExactRatio,
        spell: Option<&SpellDefinition>,
    ) -> Option<()> {
        let scaled = |scale: i64| -> Option<u32> {
            u32::try_from(
                value
                    .numerator
                    .checked_mul(scale)?
                    .checked_div(i64::try_from(value.denominator).ok()?)?,
            )
            .ok()
        };
        if let Some(skill) = identity.strip_prefix("skill_bonus:") {
            let index = match skill {
                "fist" => 0,
                "club" => 1,
                "sword" => 2,
                "axe" => 3,
                "distance" => 4,
                "shielding" => 5,
                "fishing" => 6,
                "magic_level" => 7,
                _ => return None,
            };
            self.skills[index] = self.skills[index].checked_add(scaled(1)?)?;
        } else if let Some(augment) = identity.strip_prefix("spell_augment:") {
            let Some(spell) = spell else {
                return Some(());
            };
            if !matches!(spell.carrier, crate::spell::Carrier::Instant { .. }) {
                return Some(());
            }
            let (kind, id) = augment.rsplit_once(':')?;
            if spell
                .authored
                .as_ref()
                .and_then(|p| p.header.reference_spell_id)
                != Some(id.parse().ok()?)
            {
                return Some(());
            }
            let kind = match kind {
                "base_damage" => K::BaseDamage,
                "healing" => K::BaseHealing,
                "critical_hit_chance" => K::CriticalHitChance,
                "critical_extra_damage" => K::CriticalExtraDamage,
                "life_leech" => K::LifeLeech,
                "mana_leech" => K::ManaLeech,
                "cooldown" => K::Cooldown,
                _ => return None,
            };
            let amount = if kind == K::Cooldown {
                scaled(-1000)?
            } else {
                scaled(10000)?
            };
            self.augments.push(ItemSpellAugment {
                spell: spell.name.clone(),
                kind,
                value: amount,
            });
        }
        Some(())
    }
}

impl ProductionProficiencyCatalogue {
    pub fn cast_perks(
        &self,
        item_key: &str,
        track: &LiveProficiencyTrack,
        spell: Option<&SpellDefinition>,
    ) -> Option<CastPerks> {
        let resolved = self.resolved(item_key)?;
        if track.shape != resolved.shape {
            return None;
        }
        let definition = self.data.definitions().get(&resolved.definition_key)?;
        let mut result = CastPerks::default();
        let mut replaced = Vec::new();
        for (slot, row) in (1..).zip(&track.modifications) {
            let Some(row) = row else { continue };
            if !proficiency_modification_active(
                resolved.shape,
                track.progress,
                &track.selections,
                slot,
                row,
            ) {
                continue;
            }
            replaced.push(row.level);
            let (identity, unit, mut value) =
                shaping::modified_value(row, &resolved.definition_key)?;
            if unit == ImportedShapingUnit::Percent {
                value.denominator = value.denominator.checked_mul(100)?;
            }
            result.add(identity, value, spell)?;
        }
        for selected in resolved
            .shape
            .active_selections(track.progress, &track.selections)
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
            let value = match perk {
                ProjectV2ProficiencyPerk::SpellAugment { value, .. }
                | ProjectV2ProficiencyPerk::SkillBonus { value, .. } => *value,
                _ => continue,
            };
            result.add(&proficiency_perk_identity(perk)?, value, spell)?;
        }
        Some(result)
    }
}
