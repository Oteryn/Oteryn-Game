//! Current Map, creature-role and player-state facts for the existing composed cast owner.
//! Exact native source qualification and every HP mutation remain in their existing owners.
use super::*;
use crate::creature_damage_spell::composed::{BranchReceipt, ComposedSource};
use crate::monster_summon::{CurrentSourceCreatureRole, current_source_creature_role};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::composed::source_top_creature;
pub(in crate::gameplay_transport::monster_profile_cycle) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::composed::CurrentComposed;

pub(super) fn source_for(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
) -> Option<ComposedSource> {
    let creature = runtime.companion_snapshot(proposal.issuer).ok()?;
    if !matches!(
        current_source_creature_role(runtime, proposal.issuer).ok()?,
        CurrentSourceCreatureRole::Ordinary | CurrentSourceCreatureRole::IntrinsicMonsterSummon(_)
    ) {
        return None;
    }
    let record = native.creature_record_at(
        &creature.state.policy.definition_key,
        &creature.state.policy.definition_revision,
    )?;
    let definitions = record.attack_definitions.as_ref()?;
    let profiles = super::native_source_profiles(
        native,
        record,
        matches!(
            runtime.binding().runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ),
    )?;
    ComposedSource::from_native_parts(
        &record.profile.target,
        proposal.entry_index,
        &definitions.records,
        &profiles,
        native.source_digest(),
    )
    .ok()
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn execute(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    source: &ComposedSource,
    proposal: &ProfileAbilityProposal,
    parties: &ReferenceParties,
    now: u64,
    charms: &crate::content::charm_source::CanonicalCharmCatalogue,
    native_health_names: &crate::gameplay_transport::source_names::NativeHealthNamesData,
) -> Result<(), ()> {
    let stamp = runtime.issue_owner_work().map_err(|_| ())?;
    let prepared = prepare_source_reader_checked(
        runtime,
        states,
        attack,
        room,
        native,
        map,
        SourceShape::Composed(source),
        proposal,
        parties,
        now,
        stamp,
        false,
        None,
        None,
    )
    .await;
    let base = match prepared {
        Ok(base) => base,
        Err(PreparationError::Unavailable) => return Err(()),
        Err(PreparationError::Refused) => {
            if !map.validate_transaction(runtime).await {
                return Err(());
            }
            return Ok(());
        }
    };
    let Some(mut reader) = CurrentComposed::prepare(runtime, attack, room, source, base, now)
    else {
        return Ok(());
    };
    if reader
        .bind_native_health_names(runtime, native_health_names)
        .is_none()
    {
        return Ok(());
    }
    let Ok(catalog) =
        crate::creature_area_heal::CreatureHealCatalog::from_current_native(runtime, native)
    else {
        return Ok(());
    };
    let mut owner = std::mem::take(&mut states.monster_composed);
    let result = owner.execute_current(
        runtime,
        stamp,
        &mut super::super::super::attack::charm_combat::source_vitals::CharmSourceVitals {
            states,
            attack,
            catalogue: charms,
            root: GameplayDecisionRoot::from_bytes(native.source_digest()),
        },
        &catalog,
        source,
        proposal,
        &mut reader,
        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now),
    );
    states.monster_composed = owner;
    let Ok(outcome) = result else {
        return Ok(());
    };
    if let Some(primary) = outcome.primary {
        record_hits(
            runtime,
            states,
            attack,
            Some(proposal.issuer),
            &reader.base.players,
            primary,
            now,
        );
    }
    let semantic_now = oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now);
    for (_, target, branch) in outcome.branches {
        if branch.is_ok_and(
            |receipt| matches!(receipt, BranchReceipt::PlayerDamage(ref hit) if hit.applied > 0),
        ) && let Some((_, session)) = reader
            .base
            .players
            .iter()
            .find(|(actor, _)| *actor == target)
        {
            attack.record_player_hit_taken(runtime, states, target, *session, semantic_now);
        }
    }
    Ok(())
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod source_top_tests {
    use super::*;
    #[test]
    fn srx3_composed_source_callback_reads_actual_top_of_stacked_actors()
    -> Result<(), Box<dyn std::error::Error>> {
        let id = |tag: u8| {
            let mut value = [tag; 16];
            value[6] = 0x70;
            value[8] = 0x80;
            value
        };
        let world = crate::foundation::WorldId::decode(&id(0x81))?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            crate::foundation::ChannelId::decode(&id(0x82))?,
            crate::foundation::NodeId::decode(&id(0x83))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            crate::foundation::ChannelContentPin::from_activation(
                world,
                1,
                [1; 32],
                [2; 32],
                [3; 32],
                [4; 32],
                (10, 10, 7),
            ),
        )?;
        let mut actors = Vec::new();
        for tag in [0x84, 0x85] {
            let reservation = runtime.reserve_fresh_session(GameSessionId::decode(&id(tag))?)?;
            let actor = runtime.commit_fresh_session(reservation)?;
            runtime.initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    x: 10,
                    y: 10,
                    floor: 7,
                },
            )?;
            actors.push(actor);
        }
        assert_eq!(
            source_top_creature(&runtime, actors[1]),
            Some(true),
            "source callback must see latest canonical tile entry even with another actor below it"
        );
        assert_eq!(
            source_top_creature(&runtime, actors[0]),
            Some(false),
            "lower actor is known not-top, not missing combat facts"
        );
        Ok(())
    }
}
