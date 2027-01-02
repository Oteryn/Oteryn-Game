//! Core part of `gameplay_transport::monster_profile_cycle::source_heals`, moved unchanged from `oteryn-gameplay-dispatch`.

/// Whether every effect of `details` is only something to see.
pub fn only_shows(details: &crate::content::ProjectV2AbilityDetails) -> bool {
    use crate::content::{ProjectV2AbilityEffect, ProjectV2InlineEffectOperation};
    !details.effects.is_empty()
        && details.variants.is_empty()
        && details.encounter.is_none()
        && details.effects.iter().all(|effect| {
            matches!(effect, ProjectV2AbilityEffect::Inline(inline)
                if matches!(inline.operation, ProjectV2InlineEffectOperation::PresentationOnly))
        })
}

/// The magic effect an ability authors: on itself or on the one Effect it executes.
pub fn cast_effect(
    profiles: &[crate::content::ProjectV2AuthoringProfile],
    ability: &crate::content::ProjectV2DefinitionRef,
) -> Option<u16> {
    use crate::content::{ProjectV2AbilityEffect, ProjectV2AuthoringProfileData as Data};
    let data = |target: &crate::content::ProjectV2DefinitionRef| {
        profiles
            .iter()
            .find(|profile| profile.target == *target)
            .map(|profile| &profile.data)
    };
    let Some(Data::Ability(authored)) = data(ability) else {
        return None;
    };
    let presentation =
        authored
            .details
            .as_ref()?
            .effects
            .iter()
            .find_map(|effect| match effect {
                ProjectV2AbilityEffect::Inline(inline) => inline.presentation.as_ref(),
                ProjectV2AbilityEffect::Executable(target) => match data(target) {
                    Some(Data::Effect(effect)) => effect.presentation.as_ref(),
                    _ => None,
                },
            })?;
    match crate::spell::spell_presentations::resolve_source_cue(
        presentation.impact_asset_binding.as_deref()?,
    )? {
        crate::spell::spell_presentations::Cue::Effect(effect) => Some(effect),
        _ => None,
    }
}
