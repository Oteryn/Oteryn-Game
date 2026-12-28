//! Selected SpellAugment and SkillBonus rewards follow the currently worn weapon.
use crate::spell::{SpellDefinition, owned_cast_facts::OwnedCastFacts};
#[cfg(test)]
use oteryn_gameplay_content::content::item_spell_augments::ItemSpellAugmentKind as K;

impl<H: crate::gameplay_transport::host::ProgressionHost>
    crate::gameplay_transport::host::ProgressionOwner<'_, '_, '_, '_, H>
{
    /// Called under the cast's runtime/spell locks after its current equipment read.
    pub fn install_cast_proficiency(&self, spell: &SpellDefinition, owned: &mut OwnedCastFacts) {
        let Some(catalogue) = &self.proficiency_catalogue else {
            return;
        };
        let Some(weapon) = owned.equipment().items.iter().find(|item| item.slot == 5) else {
            return;
        };
        let Ok(sessions) = self.host.proficiencies().lock() else {
            return;
        };
        let Some(track) = sessions
            .get(&owned.binding.session)
            .and_then(|owner| owner.track(&weapon.definition.production_key))
        else {
            return;
        };
        let Some(perks) =
            catalogue.cast_perks(&weapon.definition.production_key, track, Some(spell))
        else {
            return;
        };
        owned.access.proficiency_skills = perks.skills;
        if let Some(magnitude) = &mut owned.access.magnitude {
            magnitude.item_augments.extend(perks.augments);
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    reason = "committed catalogue and authored spell fixtures"
)]
mod tests {
    use super::super::ProductionProficiencyCatalogue;
    use super::*;

    #[test]
    fn c11r_amber_selected_augments_and_skills_use_global_rewards() {
        let catalogue = ProductionProficiencyCatalogue::embedded().expect("catalogue");
        let key = "oteryn:item.tibia.i50239";
        let mut track = catalogue.empty_track(key).expect("amber track");
        track.progress = track.shape.track_shape().final_progress();
        track.selections = vec![None, Some(0), Some(0), Some(0), Some(1), None, None];
        let data: serde_json::Value = serde_json::from_slice(include_bytes!(
            "../../../../../tools/content-schema/spell-authoring/samples/executable-spell-catalog.json"
        )).expect("spells");
        let spell = |key: &str| {
            let row = data["bundles"]
                .as_array()
                .expect("bundles")
                .iter()
                .find(|row| {
                    row["bundle"]["spell"]["identity"]["key"] == format!("candidate:spell/{key}")
                })
                .expect("spell row");
            oteryn_gameplay_content::content::spell_data::authoring::spell_from_bundle(
                &row["bundle"],
                &row["dependencies"],
            )
            .expect("authored spell")
        };
        let knockout = spell("devastating_knockout");
        let perks = catalogue
            .cast_perks(key, &track, Some(&knockout))
            .expect("perks");
        assert_eq!(perks.skills, [0, 0, 0, 0, 0, 0, 0, 2]);
        assert_eq!(
            perks
                .augments
                .iter()
                .filter(|p| p.kind == K::BaseDamage)
                .map(|p| p.value)
                .sum::<u32>(),
            500
        );
        assert_eq!(
            perks
                .augments
                .iter()
                .filter(|p| p.kind == K::CriticalExtraDamage)
                .map(|p| p.value)
                .sum::<u32>(),
            1400
        );
        assert!(perks.augments.iter().all(|p| p.kind != K::Cooldown));
        let other = catalogue
            .cast_perks(key, &track, Some(&spell("tiger_clash")))
            .expect("other spell");
        assert!(other.augments.is_empty());
        assert_eq!(other.skills[7], 2);
        track.progress = 0;
        let unearned = catalogue
            .cast_perks(key, &track, Some(&knockout))
            .expect("unearned");
        assert_eq!(unearned.skills, [0; 8]);
        assert!(unearned.augments.is_empty());
    }
}
