//! Numerical observations from the already fenced Character/Equipment/Wheel reads.
//! Baseline approximation is selected by qualified Content, never by a client or env flag.

use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::RawCastDurableFacts;
use crate::foundation::CharacterId;
use crate::gameplay_transport::spell_access_facts::AccessFactsError;
use crate::spell::magnitude_owner::{
    ExactRatio, MagnitudeOwnedAttributes, MagnitudeOwnerBinding, MagnitudePolicy,
};
use crate::spell::owned_cast_facts::{CastFactsBinding, CurrentProjection};
use std::collections::BTreeMap;

pub fn validate_current_binding(
    raw: &RawCastDurableFacts,
    binding: &CastFactsBinding,
    native: &NativeGameplayState,
) -> Result<(), AccessFactsError> {
    let equipment = &raw.equipment;
    if equipment.character != binding.character
        || *raw.fence.character_id.as_bytes() != binding.character
        || raw.fence.game_session_id != binding.session
        || raw.command.game_session_id() != binding.session
        || raw.fence.character_lease_generation != binding.lease_generation
        || raw.fence.connection_generation.get() != binding.connection_generation
        || equipment.character_revision != binding.character_revision
        || equipment.revision != binding.equipment_revision
        || equipment.content_digest != binding.content_digest
        || native.source_digest() != binding.content_digest
        || raw.level == 0
        || binding.character_revision == 0
        || binding.equipment_revision == 0
    {
        return Err(AccessFactsError::Unavailable(
            "magnitude durable owner binding",
        ));
    }
    Ok(())
}

/// Current build/condition observations for the auto-attack owner; these are data,
/// not permission to attack, and do not claim unqualified equipment modifiers.
#[allow(
    dead_code,
    reason = "D1125 attack caller is composed after #2192; current facts confer no attack authority"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentAttackSkills {
    pub binding: CastFactsBinding,
    pub level: u32,
    /// Native build order: fist, club, sword, axe, distance, shielding, fishing.
    pub skills: [u32; 7],
}

#[allow(
    dead_code,
    reason = "D1125 attack caller is composed after #2192; current facts confer no attack authority"
)]
pub fn project_current_attack_skills(
    raw: &RawCastDurableFacts,
    binding: &CastFactsBinding,
    native: &NativeGameplayState,
    player: &crate::spell::cast::PlayerSpellState,
    now_micros: u64,
) -> Result<CurrentAttackSkills, AccessFactsError> {
    validate_current_binding(raw, binding, native)?;
    if player.revision() != binding.player_revision || player.character_facts().level != raw.level {
        return Err(AccessFactsError::Unavailable(
            "attack current player binding",
        ));
    }
    let skills = player
        .owned_effective_skills(&raw.build, now_micros)
        .map_err(|_| AccessFactsError::Unavailable("attack current build and conditions"))?;
    Ok(CurrentAttackSkills {
        binding: binding.clone(),
        level: raw.level,
        skills,
    })
}

pub fn project(
    raw: &RawCastDurableFacts,
    binding: &CastFactsBinding,
    native: &NativeGameplayState,
    wheel: Option<&CurrentProjection<BTreeMap<String, u8>>>,
    premium: Option<&CurrentProjection<bool>>,
    promoted: bool,
    now_micros: u64,
) -> Result<Option<MagnitudeOwnedAttributes>, AccessFactsError> {
    validate_current_binding(raw, binding, native)?;
    let equipment = &raw.equipment;
    // No advanced modifier owner is registered yet. Strict Content keeps its refusal.
    if native.magnitude_policy() == MagnitudePolicy::Strict {
        return Ok(None);
    }
    for item in &equipment.items {
        if item.quantity == 0
            || item.state_revision == 0
            || native
                .item_policy(
                    &item.definition.production_key,
                    &item.definition.revision_ref,
                )
                .is_none()
        {
            return Err(AccessFactsError::Unavailable(
                "magnitude current Item policy",
            ));
        }
    }
    let wheel_observation = project_current_wheel_flat(
        binding,
        raw.build.vocation(),
        native.wheel_profile(),
        wheel,
        premium,
        promoted,
        now_micros,
    )?;
    let wheel_flat = wheel_observation.map(|(flat, _)| flat);
    let wheel_revision = wheel_observation.map(|(_, revision)| revision);
    // Reuse the auto-attack equipment owner and intrinsic critical composition.
    // Keep base and equipment separate for the magnitude owner's condition stages.
    let offence =
        oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::equipped_offence(equipment, native)
            .ok_or(AccessFactsError::Unavailable("magnitude equipment offence"))?;
    let (base_chance, base_extra) =
        oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence::default()
            .player_critical();
    let (total_chance, total_extra) = offence.player_critical();
    let onslaught = oteryn_gameplay_foundation::scheduled_events::current_rates()
        .overload_profile
        .map_or(0, |event| event.onslaught_permyriad());
    let fatal_chance_permyriad = if onslaught > 0 {
        Some(ExactRatio {
            numerator: i64::try_from(offence.fatal_chance(onslaught))
                .map_err(|_| AccessFactsError::Unavailable("magnitude onslaught chance"))?,
            denominator: 10_000,
        })
    } else {
        None
    };
    let attributes = MagnitudeOwnedAttributes {
        policy: native.magnitude_policy(),
        item_augments: equipment
            .items
            .iter()
            .filter_map(|item| {
                native.item_policy(
                    &item.definition.production_key,
                    &item.definition.revision_ref,
                )
            })
            .flat_map(|policy| policy.record().attributes.spell_augments.iter().cloned())
            .collect(),
        owner_revisions: Some((
            equipment.character_revision,
            equipment.revision,
            wheel_revision,
        )),
        binding: MagnitudeOwnerBinding {
            actor: binding.actor,
            session: binding.session,
            character: CharacterId::decode(&binding.character)
                .map_err(|_| AccessFactsError::Unavailable("magnitude Character identity"))?,
            lease_generation: binding.lease_generation,
            player_revision: binding.player_revision,
            content_digest: binding.content_digest,
        },
        base_critical_chance_permyriad: Some(base_chance),
        base_critical_extra_permyriad: Some(i32::from(base_extra)),
        equipment_critical_chance_permyriad: Some(total_chance - base_chance),
        equipment_critical_extra_permyriad: Some(i32::from(total_extra - base_extra)),
        fatal_chance_permyriad,
        armor_penetration_permyriad: None,
        elemental_pierce_permyriad: None,
        wheel_effects: None,
        wheel_flat_damage: wheel_flat.map(|value| value.0),
        wheel_flat_healing: wheel_flat.map(|value| value.1),
        source_damage_multiplier_percent: None,
        source_healing_multiplier_percent: None,
        healing_dealt_percent: None,
        monster_armor_disabled: None,
        inactive_extra_stages: None,
    };
    #[cfg(any(test, feature = "test-support"))]
    eprintln!(
        "spell magnitude baseline omitted={:?}",
        attributes.omitted_modifiers()
    );
    Ok(Some(attributes))
}

pub type WheelFlatObservation = ((i32, i32), u64);

/// Consumes the same-transaction projection, not the admitted session's cached allocation.
/// Missing authority stays unknown; known zero requires a complete current four-domain read.
pub fn project_current_wheel_flat(
    binding: &CastFactsBinding,
    vocation: &str,
    profile: Option<&oteryn_gameplay_content::content::spell_wheel_profile::CompiledWheelProfile>,
    wheel: Option<&CurrentProjection<BTreeMap<String, u8>>>,
    premium: Option<&CurrentProjection<bool>>,
    promoted: bool,
    now: u64,
) -> Result<Option<WheelFlatObservation>, AccessFactsError> {
    let Some(wheel) = wheel.filter(|p| p.current(binding, now)) else {
        return Ok(None);
    };
    let Some(premium) = premium.filter(|p| p.current(binding, now) && p.value) else {
        return Ok(None);
    };
    if wheel.valid_until_micros > premium.valid_until_micros
        || wheel.authority_revision != binding.character_revision
    {
        return Err(AccessFactsError::Unavailable(
            "Wheel magnitude current authority",
        ));
    }
    let Some(profile) = profile else {
        return Ok(None);
    };
    if profile.source_digest() != binding.content_digest {
        return Err(AccessFactsError::Unavailable("Wheel magnitude Content pin"));
    }
    let ruleset = crate::wheel_gem_data::WheelGemData::embedded()
        .ok()
        .and_then(|data| data.wheel_ruleset().ok())
        .ok_or(AccessFactsError::Unavailable(
            "Wheel magnitude accepted ruleset",
        ))?;
    // The build keeps the base vocation after promotion; the durable promotion read decides.
    if !promoted {
        return Ok(None);
    }
    let rules = ruleset
        .vocation(vocation)
        .ok_or(AccessFactsError::Unavailable("Wheel magnitude vocation"))?;
    let colours = oteryn_gameplay_progression::spell_wheel::revelation_colours(rules, &wheel.value)
        .ok_or(AccessFactsError::Unavailable(
            "Wheel magnitude complete stage read",
        ))?;
    let flat = profile
        .flat_stats(&colours)
        .map_err(|_| AccessFactsError::Unavailable("Wheel magnitude source stages"))?;
    Ok(Some((flat, wheel.authority_revision)))
}
