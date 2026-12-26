//! Numerical observations from the already fenced Character/Equipment/Wheel reads.
//! Baseline approximation is selected by qualified Content, never by a client or env flag.
#[cfg(test)]
use crate::spell::owned_cast_facts::{CastFactsBinding, CurrentProjection};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::spell_magnitude_facts::project_current_wheel_flat;
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::spell_magnitude_facts::{
    CurrentAttackSkills, project, project_current_attack_skills,
};
#[cfg(test)]
use std::collections::BTreeMap;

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
