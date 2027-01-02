//! Animate Dead is an ordinary acquired Skeleton with its real master/corpse
//! receipt. It never creates or changes the separate Familiar snapshot owner.
//! The root supplies independently current acquisition restrictions; absence
//! of the actual skull/group producer is a refusal before physical allocation.
#[cfg(test)]
use super::*;
#[cfg(test)]
use crate::durability::spell_items_abi::DurableCorpseReservation;
#[cfg(test)]
use crate::spell::companion_lifecycle::{AcquisitionOwnerFacts, CompanionSpawnReservation};

#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::native_companion_item_cast::prepare_corpse_spawn;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::native_companion_item_cast::qualify_current_black_skull;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::native_companion_item_cast::prepare;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod restriction_authority_tests {
    #![allow(clippy::expect_used)]
    use super::*;
    use crate::spell::owned_cast_facts::{CastFactsBinding, CurrentProjection};

    fn current_binding() -> CastFactsBinding {
        let (_, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(93);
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

    #[test]
    fn missing_expired_or_unissued_skull_projection_is_unavailable() {
        let binding = current_binding();
        assert_eq!(
            qualify_current_black_skull(None, &binding, 99),
            Err(SpellCastDisposition::NotAvailable)
        );
        let mut projection = CurrentProjection {
            binding: binding.clone(),
            authority_revision: 7,
            valid_until_micros: 100,
            value: false,
        };
        assert_eq!(
            qualify_current_black_skull(Some(&projection), &binding, 99),
            Ok(false)
        );
        assert_eq!(
            qualify_current_black_skull(Some(&projection), &binding, 100),
            Err(SpellCastDisposition::NotAvailable)
        );
        projection.authority_revision = 0;
        assert_eq!(
            qualify_current_black_skull(Some(&projection), &binding, 99),
            Err(SpellCastDisposition::NotAvailable)
        );
    }

    #[test]
    fn skull_projection_cannot_substitute_any_caster_owner_binding() {
        let binding = current_binding();
        let projection = CurrentProjection {
            binding: binding.clone(),
            authority_revision: 7,
            valid_until_micros: 100,
            value: true,
        };
        assert_eq!(
            qualify_current_black_skull(Some(&projection), &binding, 99),
            Ok(true)
        );
        let (mut other_runtime, _, other_session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(94);
        let reservation = other_runtime
            .reserve_fresh_session(binding.session)
            .expect("real second slot");
        let other_actor = other_runtime
            .commit_fresh_session(reservation)
            .expect("real second actor");
        for field in 0..9 {
            let mut actual = binding.clone();
            match field {
                0 => actual.actor = other_actor,
                1 => actual.session = other_session,
                2 => actual.character = [8; 16],
                3 => actual.character_revision += 1,
                4 => actual.lease_generation += 1,
                5 => actual.connection_generation += 1,
                6 => actual.player_revision += 1,
                7 => actual.content_digest = [8; 32],
                _ => actual.equipment_revision += 1,
            }
            assert_eq!(
                qualify_current_black_skull(Some(&projection), &actual, 99),
                Err(SpellCastDisposition::NotAvailable),
                "substituted field {field}"
            );
        }
    }
}

#[cfg(test)]
mod animate_dead_tests {
    use super::*;
    use crate::content::{
        ProjectV2AuthoringProfileData, native_gameplay::test_support::activated_with_loot_tables,
    };
    use crate::foundation::{ChannelContentPin, ChannelId, NodeId, WorldId};
    use oteryn_gameplay_durability::durability::native_world_items::QualifiedItemDefinition;

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    fn id(tag: u8) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes[15] = tag;
        bytes
    }

    fn debug(error: impl std::fmt::Debug) -> String {
        format!("{error:?}")
    }

    fn prepare_at(
        dx: i32,
        dy: i32,
    ) -> TestResult<Result<CompanionSpawnReservation, SpellCastDisposition>> {
        let world = WorldId::decode(&id(1)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let entry = pin.qualified_room();
        let map = crate::map::spell_tiles::tests::movement_arena::world();
        let at = map.start();
        let start = crate::content::NativeEntryStart {
            x: i32::from(at.x),
            y: i32::from(at.y),
            floor: -i16::from(at.floor),
        };
        let room = entry
            .bundle_view(
                map.movement_cells(entry.movement_cells()).map_err(debug)?,
                map.frame_binding_digest(world),
                map.map_revision_digest(),
                start,
            )
            .ok_or("Animate Dead arena")?;
        let native = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("native gameplay")?;
        let spell = native.spell_book().rune(3203).ok_or("Animate Dead Rune")?;
        let Execution::NativeProfile(profile) = &spell.execution else {
            return Err("Animate Dead native profile".into());
        };
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2)).map_err(debug)?,
            NodeId::decode(&id(3)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                room.frame_binding().digest(),
                room.map_revision_digest(),
                (start.x, start.y, start.floor),
            ),
        )
        .map_err(debug)?;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let session = GameSessionId::decode(&id(4)).map_err(debug)?;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let target = MovementLocalPosition {
            x: start.x + dx,
            y: start.y + dy,
            floor: start.floor,
        };
        let address = SpellGroundTarget::from_native_owner(&room, &runtime, target)?;
        let creature = native
            .creature_profiles()
            .records
            .iter()
            .find(|record| record.profile.target.key == "oteryn:creature.goldhanded_cultist")
            .ok_or("corpse Creature profile")?;
        let ProjectV2AuthoringProfileData::Creature(creature) = &creature.profile.data else {
            return Err("expected Creature profile".into());
        };
        let corpse_ref = creature
            .details
            .as_ref()
            .and_then(|details| details.corpse_item.as_ref())
            .ok_or("Creature corpse definition")?;
        let item = native
            .item_policy(&corpse_ref.key, &corpse_ref.revision)
            .ok_or("corpse Item policy")?;
        let corpse = DurableCorpseReservation {
            item_instance_id: id(5),
            definition: QualifiedItemDefinition::from_native_policy(item)?.definition,
            state_revision: 1,
            top_down_ordinal: 1,
            placement: address.placement(id(6).to_vec()),
            mint_transaction_id: id(7),
            quantity: 1,
            contents: Vec::new(),
        };
        Ok(prepare_corpse_spawn(
            &runtime,
            &room,
            actor,
            session,
            crate::domain::CharacterId::from_bytes(id(8)).map_err(debug)?,
            profile,
            &corpse,
            &AcquisitionOwnerFacts {
                mana: 0,
                has_infinite_mana: false,
                can_summon_all: false,
                can_convince_all: false,
                black_skull: false,
            },
        ))
    }

    #[test]
    fn animate_dead_refuses_a_corpse_outside_the_far_use_view() -> TestResult {
        let result = prepare_at(8, 0)?;
        assert_eq!(
            result
                .as_ref()
                .map(CompanionSpawnReservation::consume_rune_charge),
            Err(&SpellCastDisposition::TargetIllegal)
        );
        Ok(())
    }

    #[test]
    fn animate_dead_adjacent_corpse_raises_skeleton() -> TestResult {
        let spawn = prepare_at(1, 1)?.map_err(debug)?;
        assert_eq!(spawn.creature_definition_key(), "oteryn:creature.skeleton");
        assert!(spawn.consume_rune_charge());
        Ok(())
    }
}
