//! Numerical observations from the already fenced Character/Equipment/Wheel reads.
//! Baseline approximation is selected by qualified Content, never by a client or env flag.
use super::spell_access_facts::AccessFactsError;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_equipment::RawCastDurableFacts;
use crate::foundation::CharacterId;
use crate::spell::magnitude_owner::{
    ExactRatio, MagnitudeOwnedAttributes, MagnitudeOwnerBinding, MagnitudePolicy,
};
use crate::spell::owned_cast_facts::{CastFactsBinding, CurrentProjection};
use std::collections::BTreeMap;

fn validate_current_binding(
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
        super::equipment_move::equipment_effects_owner::equipped_offence(equipment, native)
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
    #[cfg(test)]
    eprintln!(
        "spell magnitude baseline omitted={:?}",
        attributes.omitted_modifiers()
    );
    Ok(Some(attributes))
}

type WheelFlatObservation = ((i32, i32), u64);

/// Consumes the same-transaction projection, not the admitted session's cached allocation.
/// Missing authority stays unknown; known zero requires a complete current four-domain read.
fn project_current_wheel_flat(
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used)]
mod wheel_magnitude_tests {
    use super::*;
    use oteryn_gameplay_content::content::spell_wheel_profile::CompiledWheelProfile;
    fn binding() -> CastFactsBinding {
        let (_, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(87);
        CastFactsBinding {
            actor,
            session,
            character: [7; 16],
            character_revision: 4,
            lease_generation: 1,
            connection_generation: 1,
            player_revision: 3,
            content_digest: [9; 32],
            equipment_revision: 2,
        }
    }
    fn profile(digest: [u8; 32]) -> CompiledWheelProfile {
        CompiledWheelProfile::from_active_artifact(
            include_bytes!(
                "../../../../../tools/content-schema/native-gameplay/wheel-profile.json"
            ),
            digest,
        )
        .expect("actual accepted source profile")
    }
    fn wheel(
        binding: &CastFactsBinding,
        stages: [u8; 4],
    ) -> CurrentProjection<BTreeMap<String, u8>> {
        vocation_wheel(binding, "elder_druid", stages)
    }
    fn vocation_wheel(
        binding: &CastFactsBinding,
        vocation: &str,
        stages: [u8; 4],
    ) -> CurrentProjection<BTreeMap<String, u8>> {
        let ruleset = crate::wheel_gem_data::WheelGemData::embedded()
            .expect("accepted Wheel")
            .wheel_ruleset()
            .expect("accepted ruleset");
        let keys = &ruleset
            .vocation(vocation)
            .expect("actual vocation")
            .revelations;
        CurrentProjection {
            binding: binding.clone(),
            authority_revision: binding.character_revision,
            valid_until_micros: 100,
            value: keys.iter().cloned().zip(stages).collect(),
        }
    }
    fn premium(binding: &CastFactsBinding) -> CurrentProjection<bool> {
        CurrentProjection {
            binding: binding.clone(),
            authority_revision: 8,
            valid_until_micros: 100,
            value: true,
        }
    }
    #[test]
    fn wheel_magnitude_uses_exact_source_stage_numbers_and_current_zero_is_proven() {
        let b = binding();
        let p = profile(b.content_digest);
        let prem = premium(&b);
        assert_eq!(
            project_current_wheel_flat(
                &b,
                "elder_druid",
                Some(&p),
                Some(&wheel(&b, [0, 1, 2, 3])),
                Some(&prem),
                true,
                99
            )
            .expect("current source flat"),
            Some(((33, 33), 4))
        );
        assert_eq!(
            project_current_wheel_flat(
                &b,
                "elder_druid",
                Some(&p),
                Some(&wheel(&b, [0; 4])),
                Some(&prem),
                true,
                99
            )
            .expect("current zero"),
            Some(((0, 0), 4))
        );
    }
    #[test]
    fn wheel_magnitude_gates_on_durable_promotion_not_the_stored_base_vocation() {
        // The build keeps the base vocation after promotion; only the durable promotion
        // read decides whether the Wheel flat applies.
        let b = binding();
        let p = profile(b.content_digest);
        let prem = premium(&b);
        let w = vocation_wheel(&b, "monk", [3; 4]);
        assert_eq!(
            project_current_wheel_flat(&b, "monk", Some(&p), Some(&w), Some(&prem), true, 1)
                .expect("promoted monk"),
            Some(((80, 80), 4))
        );
        assert!(
            project_current_wheel_flat(&b, "monk", Some(&p), Some(&w), Some(&prem), false, 1)
                .expect("unpromoted monk")
                .is_none()
        );
    }
    #[test]
    fn wheel_magnitude_missing_expired_or_negative_authority_stays_unknown() {
        let b = binding();
        let p = profile(b.content_digest);
        let w = wheel(&b, [3; 4]);
        let mut prem = premium(&b);
        assert!(
            project_current_wheel_flat(&b, "elder_druid", Some(&p), None, Some(&prem), true, 1)
                .expect("missing Wheel")
                .is_none()
        );
        assert!(
            project_current_wheel_flat(&b, "elder_druid", None, Some(&w), Some(&prem), true, 1)
                .expect("missing profile")
                .is_none()
        );
        assert!(
            project_current_wheel_flat(&b, "elder_druid", Some(&p), Some(&w), None, true, 1)
                .expect("missing Premium")
                .is_none()
        );
        assert!(
            project_current_wheel_flat(
                &b,
                "elder_druid",
                Some(&p),
                Some(&w),
                Some(&prem),
                true,
                100
            )
            .expect("expired")
            .is_none()
        );
        prem.value = false;
        assert!(
            project_current_wheel_flat(&b, "elder_druid", Some(&p), Some(&w), Some(&prem), true, 1)
                .expect("negative Premium")
                .is_none()
        );
        prem.value = true;
        assert!(
            project_current_wheel_flat(&b, "druid", Some(&p), Some(&w), Some(&prem), false, 1)
                .expect("unpromoted")
                .is_none()
        );
    }
    #[test]
    fn wheel_magnitude_rejects_partial_malformed_wrong_revision_and_wrong_content_proofs() {
        let b = binding();
        let p = profile(b.content_digest);
        let prem = premium(&b);
        let mut w = wheel(&b, [1; 4]);
        let key = w.value.keys().next().expect("real source key").clone();
        w.value.remove(&key);
        assert!(
            project_current_wheel_flat(&b, "elder_druid", Some(&p), Some(&w), Some(&prem), true, 1)
                .is_err()
        );
        w = wheel(&b, [4, 0, 0, 0]);
        assert!(
            project_current_wheel_flat(&b, "elder_druid", Some(&p), Some(&w), Some(&prem), true, 1)
                .is_err()
        );
        w = wheel(&b, [1; 4]);
        w.authority_revision += 1;
        assert!(
            project_current_wheel_flat(&b, "elder_druid", Some(&p), Some(&w), Some(&prem), true, 1)
                .is_err()
        );
        w = wheel(&b, [1; 4]);
        w.valid_until_micros += 1;
        assert!(
            project_current_wheel_flat(&b, "elder_druid", Some(&p), Some(&w), Some(&prem), true, 1)
                .is_err()
        );
        w = wheel(&b, [1; 4]);
        assert!(
            project_current_wheel_flat(
                &b,
                "elder_druid",
                Some(&profile([8; 32])),
                Some(&w),
                Some(&prem),
                true,
                1
            )
            .is_err()
        );
        assert!(
            project_current_wheel_flat(
                &b,
                "master_sorcerer",
                Some(&p),
                Some(&w),
                Some(&prem),
                true,
                1
            )
            .is_err()
        );
    }
    #[test]
    fn wheel_magnitude_retained_proof_cannot_follow_replaced_cast_owners() {
        let b = binding();
        let p = profile(b.content_digest);
        let w = wheel(&b, [3; 4]);
        let prem = premium(&b);
        let (mut runtime, _, _) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(87);
        let other_session =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(88).2;
        let reservation = runtime
            .reserve_fresh_session(other_session)
            .expect("actual second actor reservation");
        let other_actor = runtime
            .commit_fresh_session(reservation)
            .expect("actual second actor");
        assert_ne!(other_actor, b.actor);
        for field in 0..9 {
            let mut current = b.clone();
            match field {
                0 => current.character[0] ^= 1,
                1 => current.character_revision += 1,
                2 => current.equipment_revision += 1,
                3 => current.lease_generation += 1,
                4 => current.connection_generation += 1,
                5 => current.player_revision += 1,
                6 => current.content_digest[0] ^= 1,
                7 => current.actor = other_actor,
                _ => current.session = other_session,
            }
            assert!(
                project_current_wheel_flat(
                    &current,
                    "elder_druid",
                    Some(&p),
                    Some(&w),
                    Some(&prem),
                    true,
                    1
                )
                .expect("stale withheld")
                .is_none(),
                "owner field {field}"
            );
        }
    }
}
