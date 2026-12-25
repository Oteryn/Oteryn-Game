//! Native-only closed self-heals use the existing physical heal owner and replay ledger.
use crate::content::native_gameplay::NativeGameplayState;
use crate::creature_auto_attack::ProfileAbilityProposal;
use crate::foundation::{
    CarrierError, ChannelRuntimeV1, CreatureSelfHealLedger, OwnerDamageResult,
};
use oteryn_gameplay_encounters::self_heal_qualification::QualifiedCreatureSelfHeal;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

pub(super) fn execute(
    runtime: &mut ChannelRuntimeV1,
    ledger: &mut CreatureSelfHealLedger,
    content: &mut Option<[u8; 32]>,
    native: &NativeGameplayState,
    proposals: &[ProfileAbilityProposal],
) {
    if runtime.owner_fence().is_err()
        || runtime.content_pin().server_artifact_digest() != native.source_digest()
    {
        return;
    }
    if *content != Some(native.source_digest()) {
        *ledger = CreatureSelfHealLedger::default();
        *content = Some(native.source_digest());
    }
    for proposal in proposals {
        let _ = apply(runtime, ledger, native, proposal);
    }
}

pub(in crate::gameplay_transport) fn apply(
    runtime: &mut ChannelRuntimeV1,
    ledger: &mut CreatureSelfHealLedger,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
) -> Result<OwnerDamageResult, CarrierError> {
    if runtime.current_live_creature_identity(proposal.issuer)? != b"oteryn:creature.fugue" {
        return Err(CarrierError::CreatureTargetMismatch);
    }
    let heal = prepare(runtime, native, "oteryn:creature.fugue", proposal)?;
    if heal.removes_paralysis {
        return Err(CarrierError::PlanConflict);
    }
    runtime.commit_creature_self_heal(
        ledger,
        &heal.registration,
        proposal.issuer,
        heal.sequence,
        heal.draw,
    )
}

/// The healing defence a player's creature chose, whatever its species.
pub(in crate::gameplay_transport) fn heal_companion(
    runtime: &mut ChannelRuntimeV1,
    ledger: &mut CreatureSelfHealLedger,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
    now: u64,
) -> Result<OwnerDamageResult, CarrierError> {
    let creature = runtime.companion_snapshot(proposal.issuer)?;
    if creature.state.master.is_none() {
        return Err(CarrierError::CreatureTargetMismatch);
    }
    let heal = prepare(
        runtime,
        native,
        &creature.state.policy.definition_key,
        proposal,
    )?;
    if heal.removes_paralysis {
        return runtime.commit_creature_self_heal_and_cure(
            ledger,
            &heal.registration,
            proposal.issuer,
            heal.sequence,
            heal.draw,
            now,
        );
    }
    runtime.commit_creature_self_heal(
        ledger,
        &heal.registration,
        proposal.issuer,
        heal.sequence,
        heal.draw,
    )
}

struct PreparedHeal {
    registration: crate::foundation::CreatureSelfHealRegistration,
    sequence: u64,
    draw: i64,
    removes_paralysis: bool,
}

/// The heal of one think of `creature`, drawn from its own healing defence.
fn prepare(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    creature: &str,
    proposal: &ProfileAbilityProposal,
) -> Result<PreparedHeal, CarrierError> {
    use crate::ai_think::profile_schedule::ScheduleList;
    if proposal.list != ScheduleList::Defence || proposal.target != proposal.issuer {
        return Err(CarrierError::CreatureTargetMismatch);
    }
    let row = native
        .creature_records(creature)
        .next()
        .ok_or(CarrierError::PlanConflict)?;
    let crate::content::ProjectV2AuthoringProfileData::Behavior(behavior) = &row
        .behavior
        .as_ref()
        .ok_or(CarrierError::PlanConflict)?
        .data
    else {
        return Err(CarrierError::PlanConflict);
    };
    if behavior
        .defenses
        .get(proposal.entry_index)
        .is_none_or(|entry| entry.ability != proposal.ability)
    {
        return Err(CarrierError::PlanConflict);
    }
    let id = proposal.occurrence.id().as_str();
    let mut parts = id.rsplitn(4, ':');
    if parts.next().and_then(|v| v.parse::<usize>().ok()) != Some(proposal.entry_index)
        || parts.next() != Some("defence")
    {
        return Err(CarrierError::PlanConflict);
    }
    let sequence = parts
        .next()
        .and_then(|v| v.parse::<u64>().ok())
        .ok_or(CarrierError::PlanConflict)?;
    let actor = proposal
        .issuer
        .placement_identity()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if parts.next() != Some(format!("ai-profile:{actor}").as_str()) {
        return Err(CarrierError::PlanConflict);
    }
    let source = QualifiedCreatureSelfHeal::qualify_current_native(
        runtime,
        native,
        &row.profile.target.key,
        &proposal.ability.key,
    )
    .map_err(|_| CarrierError::PlanConflict)?;
    let registration = source.register(runtime)?;
    let digest = Sha256::digest(id.as_bytes());
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest[..16]);
    let roll = deterministic_decision_u64(
        &GameplayDecisionRoot::from_bytes(native.source_digest()),
        DecisionOccurrenceId::from_bytes(occurrence),
        "CREATURE_SELF_HEAL",
        0,
    )
    .map_err(|_| CarrierError::PlanConflict)?;
    let (minimum, maximum) = source.magnitude_range();
    let draw = minimum + roll % (maximum - minimum + 1);
    Ok(PreparedHeal {
        registration,
        sequence,
        draw: i64::try_from(draw).map_err(|_| CarrierError::InvalidDamage)?,
        removes_paralysis: source.removes_paralysis(),
    })
}

/// Run source think rules against current creature positions and the same
/// authoritative tile transaction used for movement and combat.
pub(in crate::gameplay_transport) async fn execute_tile_ticks(
    runtime: &mut ChannelRuntimeV1,
    ledger: &mut CreatureSelfHealLedger,
    native: &NativeGameplayState,
    room: &crate::content::QualifiedNativeEntryRoom,
    map: &mut crate::movement::monster_map::CurrentMonsterMap<'_, '_>,
    now: u64,
) -> Option<u64> {
    use crate::content::ProjectV2AuthoringProfileData;
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
    use crate::map::boot::BundleCollisionIndexExt;
    use oteryn_gameplay_encounter_rules::self_heal::tile_tick;

    if runtime.owner_fence().is_err()
        || runtime.content_pin().server_artifact_digest() != native.source_digest()
    {
        return None;
    }
    let rules = tile_tick::rules();
    let mut next_tick = None;
    // A World holds tens of thousands of creatures; only the few that a rule names
    // leave the owner's scan.
    let healed = runtime.visible_creatures_identified_by(|identity| {
        rules
            .iter()
            .any(|rule| rule.creature.as_bytes() == identity)
    });
    for (actor, position) in healed {
        let Ok(identity) = runtime.current_live_creature_identity(actor) else {
            continue;
        };
        let Some(rule) = rules
            .iter()
            .find(|rule| rule.creature.as_bytes() == identity)
        else {
            continue;
        };
        let Some(profile) =
            native
                .creature_records(&rule.creature)
                .find_map(|record| match &record.profile.data {
                    ProjectV2AuthoringProfileData::Creature(profile) => Some(profile),
                    _ => None,
                })
        else {
            continue;
        };
        let Some(maximum) = profile.health else {
            continue;
        };
        next_tick = next_tick.into_iter().chain(rule.next_tick(now)).min();
        if runtime.actor_spell_reserved(actor)
            || !runtime
                .live_creature_health(actor)
                .is_some_and(|hp| rule.eligible_health(hp, maximum))
            || map
                .source_has_any_item(runtime, position, &[rule.item_id])
                .await
                != Some(true)
        {
            continue;
        }
        let sequence = rule.sequence(now);
        let digest = Sha256::new()
            .chain_update(actor.placement_identity())
            .chain_update(actor.actor_local_generation().to_be_bytes())
            .chain_update(rule.key.as_bytes())
            .chain_update(sequence.to_be_bytes())
            .finalize();
        let mut occurrence = [0; 16];
        occurrence.copy_from_slice(&digest[..16]);
        let Ok(roll) = deterministic_decision_u64(
            &GameplayDecisionRoot::from_bytes(native.source_digest()),
            DecisionOccurrenceId::from_bytes(occurrence),
            "CREATURE_TILE_HEAL",
            0,
        ) else {
            continue;
        };
        let Ok(registration) = runtime.bind_creature_self_heal(
            &rule.creature,
            &rule.key,
            maximum,
            rule.minimum,
            rule.maximum,
        ) else {
            continue;
        };
        let Ok(result) = runtime.commit_creature_self_heal(
            ledger,
            &registration,
            actor,
            sequence,
            rule.magnitude(roll) as i64,
        ) else {
            continue;
        };
        if result.applied
            && result.health_after > result.health_before
            && let NativeMovementCollisionIndex::Bundle(bundle) = room.movement_cells().index()
            && let Some(position) = super::native_callbacks::visual_position(position)
        {
            let name = profile.details.as_ref().and_then(|details| {
                oteryn_protocol_oteryn::entity_names::EntityDisplayName::new(&details.display_name)
                    .ok()
            });
            bundle
                .map()
                .facts
                .emit_movement_speech(crate::map::facts::MovementSpeech {
                    speaker: actor,
                    position,
                    talk_type: 36,
                    text: rule.speech.clone(),
                    captured_name: name,
                });
        }
    }
    next_tick
}
