//! Read-only spell modifiers from the same owners used by a current cast.
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::ComposedFreshAdmission;
#[cfg(test)]
use oteryn_gameplay_content::content::item_spell_augments::{
    ItemSpellAugment, ItemSpellAugmentKind as K,
};
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::cyclopedia::augments::{
    Capture, gem,
};
use oteryn_gameplay_progression::{wheel::WheelStages, wheel_effects::WheelRuntimeEffects};
use oteryn_protocol_oteryn::cyclopedia_character::offence::{Effect, Snapshot, SourceKind};
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn capture_cyclopedia_augments(
        &self,
        session: GameSessionId,
        equipment: &EquipmentSnapshot,
        native: &NativeGameplayState,
        wheel: Option<&WheelRuntimeEffects>,
        stages: &WheelStages,
    ) -> Result<Snapshot, ()> {
        let mut out = Capture::default();
        out.data.known_sources = SourceKind::Equipment.bit();
        let canonical = |name: &str| {
            self.spells
                .spells
                .iter()
                .find(|spell| spell.name.eq_ignore_ascii_case(name))
                .map_or_else(|| name.to_owned(), |spell| spell.name.clone())
        };
        for item in &equipment.items {
            let policy = native
                .item_policy(
                    &item.definition.production_key,
                    &item.definition.revision_ref,
                )
                .ok_or(())?;
            for augment in &policy.record().attributes.spell_augments {
                out.native(
                    SourceKind::Equipment,
                    item.slot,
                    &item.definition.production_key,
                    &canonical(&augment.spell),
                    augment,
                )?;
            }
        }
        if let Some(catalogue) = &self.proficiency_catalogue
            && let Ok(sessions) = self.states.proficiencies.lock()
        {
            out.data.known_sources |= SourceKind::Proficiency.bit();
            if let Some(weapon) = equipment.items.iter().find(|item| item.slot == 5)
                && let Some(track) = sessions
                    .get(&session)
                    .and_then(|owner| owner.track(&weapon.definition.production_key))
            {
                for spell in &self.spells.spells {
                    if let Some(perks) =
                        catalogue.cast_perks(&weapon.definition.production_key, track, Some(spell))
                    {
                        for augment in perks.spell_augments() {
                            out.native(
                                SourceKind::Proficiency,
                                5,
                                &weapon.definition.production_key,
                                &canonical(&augment.spell),
                                augment,
                            )?;
                        }
                    }
                }
            }
        }
        if let Some(wheel) = wheel {
            out.data.known_sources |= SourceKind::Wheel.bit();
            let key = "Current Wheel allocation and gems";
            for ((kind, spell), value) in &wheel.sockets.gem_values_milli {
                if let Some((effect, value)) = gem(kind, *value)? {
                    let name = if spell == "Critical Extra Damage" {
                        "All critical spell hits".into()
                    } else {
                        canonical(spell)
                    };
                    out.add(SourceKind::Wheel, 0, key, &name, effect, value)?;
                }
            }
            for spell in self
                .spells
                .spells
                .iter()
                .filter(|spell| matches!(spell.carrier, crate::spell::Carrier::Instant { .. }))
            {
                let stage = stages.spell_augment_stage(&spell.name);
                if stage > 0 {
                    out.add(
                        SourceKind::Wheel,
                        0,
                        key,
                        &spell.name,
                        Effect::WheelStage,
                        i64::from(stage),
                    )?;
                }
                let cooldown = match spell.name.as_str() {
                    "Mystic Repulse" if stage >= 1 => 4000,
                    "Thousand Fist Blows" if stage >= 2 => 4000,
                    _ => 0,
                };
                out.add(
                    SourceKind::Wheel,
                    0,
                    key,
                    &spell.name,
                    Effect::Cooldown,
                    cooldown,
                )?;
                if spell
                    .groups
                    .get(1)
                    .is_some_and(|group| group.key == "focus")
                    && wheel.active_unique_perks.contains("focus_mastery")
                {
                    out.add(
                        SourceKind::Wheel,
                        0,
                        key,
                        &spell.name,
                        Effect::GroupCooldown,
                        2000,
                    )?;
                }
            }
        }
        out.finish()
    }
}
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "cyclopedia_augments_tests.rs"]
mod tests;
