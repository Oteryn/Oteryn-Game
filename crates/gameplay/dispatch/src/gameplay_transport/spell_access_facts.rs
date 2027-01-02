//! Actual current Character/Item reads for a cast, inside its owner's physical SQL transaction.
//! Premium/learning/Wheel producers are explicit ports. Unavailable authority never becomes a grant.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]
#[cfg(test)]
use crate::durability::DurabilityError;
#[cfg(test)]
use crate::durability::character_authority::ReconciledCharacterAuthority;
#[cfg(test)]
use crate::durability::character_equipment::assert_equipment_authority_in_transaction;
#[cfg(test)]
use crate::durability::item_transfer::CurrentCharacterItemFence;
#[cfg(test)]
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef};
#[cfg(test)]
use crate::spell::owned_cast_facts::{AccessProjections, CastFactsBinding, CurrentProjection};
#[cfg(test)]
use sqlx::{Postgres, Transaction};
#[cfg(test)]
use std::collections::BTreeMap;

pub use oteryn_gameplay_dispatch_combat::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::spell_access_facts::WheelCastAccess;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::spell_access_facts::retain_wheel_read;
#[cfg(test)]
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::spell_access_facts::{
    AccessFactsError, read_owned_cast_facts_in_transaction,
};
#[cfg(test)]
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::spell_access_facts::{
    UnavailableAccessOwner, load_owned_cast_facts_in_transaction, owner_registration,
};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::spell_access_facts::{
    cast_wheel_ruleset, project_wheel_effects,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::spell_access_facts::{
    project_wheel_stages, wheel_raw_matches_binding,
};
#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::spell_access_facts::OwnedCastRead;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::spell_access_facts::draws_from_a_quiver;

#[cfg(test)]
#[allow(clippy::expect_used)]
mod wheel_projection_tests {
    use super::*;
    use crate::durability::character_wheel::{WheelAllocation, WheelDomain, WheelSlots};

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
    fn ruleset() -> crate::durability::character_wheel::WheelRuleset {
        crate::wheel_gem_data::WheelGemData::embedded()
            .expect("accepted embedded Wheel")
            .wheel_ruleset()
            .expect("Wheel ruleset")
    }
    fn premium(binding: &CastFactsBinding) -> CurrentProjection<bool> {
        CurrentProjection {
            binding: binding.clone(),
            authority_revision: 8,
            valid_until_micros: 100,
            value: true,
        }
    }
    fn zero() -> WheelAllocation {
        WheelAllocation {
            wheel_ruleset_revision: None,
            wheel_revision: 0,
            slots: WheelSlots::ZERO,
            current: true,
        }
    }
    #[test]
    fn corrupt_wheel_withholds_projection_but_transaction_or_owner_failure_rejects() {
        assert!(
            retain_wheel_read(Err(DurabilityError::InvalidStoredState))
                .expect("Wheel withheld")
                .is_none()
        );
        assert!(retain_wheel_read(Err(DurabilityError::Unavailable)).is_err());
        assert!(retain_wheel_read(Err(DurabilityError::from(sqlx::Error::RowNotFound))).is_err());
    }
    #[test]
    fn real_no_row_allocation_has_known_zero_without_inventing_wheel_revision() {
        let binding = binding();
        let ruleset = ruleset();
        let allocation = zero();
        let result = project_wheel_stages(
            &ruleset,
            &allocation,
            "elder_druid",
            1050,
            &binding,
            Some(&premium(&binding)),
            99,
            true,
        )
        .expect("current zero read");
        assert_eq!(result.authority_revision, binding.character_revision);
        assert_eq!(allocation.wheel_revision, 0);
        assert_eq!(result.valid_until_micros, 100);
        assert!(result.value.values().all(|stage| *stage == 0));
        assert!(!result.current(&binding, 100));
    }
    #[test]
    fn positive_stages_come_from_current_slots_and_current_vocation() {
        let binding = binding();
        let ruleset = ruleset();
        let mut slots = [0; crate::durability::character_wheel::WHEEL_SLOTS];
        for (index, slot) in ruleset.slots().iter().enumerate() {
            if slot.domain == WheelDomain::Green {
                slots[index] = slot.capacity;
            }
        }
        let allocation = WheelAllocation {
            wheel_ruleset_revision: Some(ruleset.revision().to_owned()),
            wheel_revision: 7,
            slots: WheelSlots::new(slots).expect("source slots"),
            current: true,
        };
        let projected = project_wheel_stages(
            &ruleset,
            &allocation,
            "elder_druid",
            1050,
            &binding,
            Some(&premium(&binding)),
            1,
            true,
        )
        .expect("current stages");
        let rules = ruleset.vocation("elder_druid").expect("actual vocation");
        assert_eq!(projected.value[&rules.revelations[0]], 3);
        assert_eq!(projected.value[&rules.revelations[1]], 0);
    }
    #[test]
    fn existing_native_consumer_labels_resolve_actual_revelation_and_spell_augment_stages() {
        let binding = binding();
        let ruleset = ruleset();
        let mut points = [0; crate::durability::character_wheel::WHEEL_SLOTS];
        for (index, slot) in ruleset.slots().iter().enumerate() {
            points[index] = slot.capacity;
        }
        let allocation = WheelAllocation {
            wheel_ruleset_revision: Some(ruleset.revision().to_owned()),
            wheel_revision: 2,
            slots: WheelSlots::new(points).expect("full source allocation"),
            current: true,
        };
        for (vocation, revelation, augment) in [
            ("elder_druid", "Twin Burst", "mass healing"),
            ("elite_knight", "Executioner's Throw", "front sweep"),
            ("master_sorcerer", "Beam Mastery", "energy wave"),
            ("royal_paladin", "Divine Empowerment", "Divine Dazzle"),
            ("exalted_monk", "Spiritual Outburst", "Mass Spirit Mend"),
        ] {
            let projected = project_wheel_stages(
                &ruleset,
                &allocation,
                vocation,
                10000,
                &binding,
                Some(&premium(&binding)),
                1,
                matches!(
                    vocation,
                    "elder_druid"
                        | "elite_knight"
                        | "exalted_monk"
                        | "royal_paladin"
                        | "master_sorcerer"
                ),
            )
            .expect("source-bound consumer labels");
            assert_eq!(projected.value[revelation], 3);
            assert_eq!(projected.value[augment], 2);
            assert!(!projected.value.contains_key("Arbitrary invented perk"));
        }
    }
    #[test]
    fn wheel_rejects_missing_expired_negative_or_revisionless_premium() {
        let binding = binding();
        let ruleset = ruleset();
        let allocation = zero();
        assert!(
            project_wheel_stages(
                &ruleset,
                &allocation,
                "elder_druid",
                1050,
                &binding,
                None,
                1,
                true,
            )
            .is_none()
        );
        let mut premium = premium(&binding);
        assert!(
            project_wheel_stages(
                &ruleset,
                &allocation,
                "elder_druid",
                1050,
                &binding,
                Some(&premium),
                100,
                true,
            )
            .is_none()
        );
        premium.value = false;
        assert!(
            project_wheel_stages(
                &ruleset,
                &allocation,
                "elder_druid",
                1050,
                &binding,
                Some(&premium),
                1,
                true,
            )
            .is_none()
        );
        premium.value = true;
        premium.authority_revision = 0;
        assert!(
            project_wheel_stages(
                &ruleset,
                &allocation,
                "elder_druid",
                1050,
                &binding,
                Some(&premium),
                1,
                true,
            )
            .is_none()
        );
    }
    #[test]
    fn independently_retained_premium_cannot_authorize_a_replaced_owner_binding() {
        let expected = binding();
        let premium = premium(&expected);
        let ruleset = ruleset();
        let (mut independent_runtime, _, _) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(87);
        let replacement_session =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(88).2;
        let reservation = independent_runtime
            .reserve_fresh_session(replacement_session)
            .expect("independent actor reservation");
        let replacement_actor = independent_runtime
            .commit_fresh_session(reservation)
            .expect("independent actor admission");
        assert_ne!(replacement_actor, expected.actor);
        for field in 0..9 {
            let mut current = expected.clone();
            match field {
                0 => current.character[0] ^= 1,
                1 => current.character_revision += 1,
                2 => current.equipment_revision += 1,
                3 => current.lease_generation += 1,
                4 => current.connection_generation += 1,
                5 => current.player_revision += 1,
                6 => current.content_digest[0] ^= 1,
                7 => current.actor = replacement_actor,
                _ => {
                    current.session =
                        crate::gameplay_transport::actor_spell::tests::runtime_with_player(88).2
                }
            }
            assert!(
                project_wheel_stages(
                    &ruleset,
                    &zero(),
                    "elder_druid",
                    1050,
                    &current,
                    Some(&premium),
                    1,
                    true,
                )
                .is_none(),
                "owner field {field}"
            );
        }
    }
    #[test]
    fn outdated_ruleset_and_ineligible_build_never_become_a_zero_stage_grant() {
        let binding = binding();
        let ruleset = ruleset();
        let premium = premium(&binding);
        let mut allocation = zero();
        allocation.current = false;
        assert!(
            project_wheel_stages(
                &ruleset,
                &allocation,
                "elder_druid",
                1050,
                &binding,
                Some(&premium),
                1,
                true,
            )
            .is_none()
        );
        allocation.current = true;
        for (vocation, level) in [
            ("druid", 1050),
            ("none", 1050),
            ("elder_druid", 50),
            ("unrecognized", 1050),
        ] {
            assert!(
                project_wheel_stages(
                    &ruleset,
                    &allocation,
                    vocation,
                    level,
                    &binding,
                    Some(&premium),
                    1,
                    matches!(
                        vocation,
                        "elder_druid"
                            | "elite_knight"
                            | "exalted_monk"
                            | "royal_paladin"
                            | "master_sorcerer"
                    ),
                )
                .is_none()
            );
        }
        let mut seed = binding;
        seed.character_revision = 0;
        assert!(
            project_wheel_stages(
                &ruleset,
                &allocation,
                "elder_druid",
                1050,
                &seed,
                Some(&super::wheel_projection_tests::premium(&seed)),
                1,
                true,
            )
            .is_none()
        );
    }

    #[test]
    fn durable_wheel_snapshot_must_match_current_character_item_and_session_fences() {
        let (runtime, _, _) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(87);
        let scope = runtime.binding();
        let mut expected = binding();
        expected.character = [
            0x01, 0x90, 0, 0, 0, 0x36, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 0x36,
        ];
        let raw = crate::durability::character_equipment::RawCastDurableFacts {
            learned: Default::default(),
            account: [6; 16],
            loyalty_points: 0,
            equipment: crate::durability::character_equipment::EquipmentSnapshot {
                character: expected.character,
                content_digest: expected.content_digest,
                character_revision: expected.character_revision,
                revision: expected.equipment_revision,
                combat_mode: None,
                items: vec![],
            },
            build: crate::durability::character_build::DurableBuildState::new(
                "elder_druid",
                (0, 0),
                [(10, 0); 7],
            )
            .expect("current build"),
            level: 1050,
            command: CommandRef::new(
                expected.session,
                crate::foundation::CommandId::new(1).expect("command"),
            ),
            fence: CurrentCharacterItemFence {
                character_id: crate::domain::CharacterId::from_bytes(expected.character)
                    .expect("character"),
                game_session_id: expected.session,
                connection_generation: crate::foundation::ConnectionGeneration::new(
                    expected.connection_generation,
                )
                .expect("connection"),
                character_lease_generation: expected.lease_generation,
                runtime_scope: scope.runtime_scope(),
                scope_ownership_generation: scope.scope_generation(),
            },
        };
        assert!(wheel_raw_matches_binding(&raw, &expected));
        for field in 0..7 {
            let mut actual = expected.clone();
            match field {
                0 => actual.character[15] ^= 1,
                1 => actual.character_revision += 1,
                2 => actual.equipment_revision += 1,
                3 => actual.lease_generation += 1,
                4 => actual.connection_generation += 1,
                5 => actual.content_digest[0] ^= 1,
                _ => {
                    actual.session =
                        crate::gameplay_transport::actor_spell::tests::runtime_with_player(88).2
                }
            }
            assert!(
                !wheel_raw_matches_binding(&raw, &actual),
                "durable field {field}"
            );
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "spell_access_facts/progression_dispatch_tests.rs"]
mod progression_dispatch_tests;

#[cfg(test)]
#[path = "../../../../../apps/game-server/tests/support/character_wheel_cast_postgres_cases.rs"]
mod character_wheel_cast_postgres_cases;
