//! The defences a monster casts on itself: closed self-heals use the existing physical heal owner
//! and replay ledger; speed, invisibility and another look the condition owner of its slot.
use crate::ai_think::profile_schedule::ScheduleList;
use crate::content::native_gameplay::NativeGameplayState;
use crate::creature_auto_attack::ProfileAbilityProposal;
use crate::foundation::{
    ApplicationFacts, CarrierError, ChannelRuntimeV1, CreatureSelfHealLedger, ExactActorRef,
    OwnerDamageResult,
};
use crate::monster_combat_lane::native_invisibility::{SelfInvisibleSource, SelfSpeedSource};
use crate::monster_summon::CurrentSourceCreatureRole;
use oteryn_gameplay_encounters::self_heal_qualification::QualifiedCreatureSelfHeal;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

/// What the casts of one pass read: the activated content, the map and the clock.
pub(in crate::gameplay_transport) struct DefenceTurn<'a> {
    pub(in crate::gameplay_transport) native: &'a NativeGameplayState,
    pub(in crate::gameplay_transport) room: &'a crate::content::QualifiedNativeEntryRoom,
    pub(in crate::gameplay_transport) now: u64,
}

/// Casts the defences that the thinks of this pass chose (Crystal monster.cpp:1352-1372). Only an
/// awake creature thinks, so a sleeping one costs nothing here, and nothing is written but the
/// creature's own slot.
pub(super) fn execute(
    runtime: &mut ChannelRuntimeV1,
    ledger: &mut CreatureSelfHealLedger,
    content: &mut Option<[u8; 32]>,
    turn: &DefenceTurn<'_>,
    proposals: &[ProfileAbilityProposal],
) {
    let native = turn.native;
    if runtime.owner_fence().is_err()
        || runtime.content_pin().server_artifact_digest() != native.source_digest()
    {
        return;
    }
    if *content != Some(native.source_digest()) {
        *ledger = CreatureSelfHealLedger::default();
        *content = Some(native.source_digest());
    }
    for proposal in proposals
        .iter()
        .filter(|proposal| proposal.list == ScheduleList::Defence)
    {
        let cast = match apply(runtime, ledger, native, proposal, turn.now) {
            Ok(result) => result.applied,
            // Not a closed self-heal: the entry is a condition or has another owner.
            Err(CarrierError::PlanConflict) => {
                casts_for_itself(runtime, proposal.issuer)
                    && (apply_condition(runtime, native, proposal, turn.now).is_some()
                        || shows_itself(runtime, native, proposal))
            }
            Err(_) => false,
        };
        if cast {
            show_cast(runtime, turn, proposal);
        }
    }
}

/// Whether the creature of `proposal` casts for itself: a wild monster or a monster's summon.
/// A player's creatures have their own turn.
fn casts_for_itself(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> bool {
    matches!(
        crate::monster_summon::current_source_creature_role(runtime, actor),
        Ok(CurrentSourceCreatureRole::Ordinary
            | CurrentSourceCreatureRole::IntrinsicMonsterSummon(_))
    )
}

/// The healing defence a monster chose, whatever its species.
pub(in crate::gameplay_transport) fn apply(
    runtime: &mut ChannelRuntimeV1,
    ledger: &mut CreatureSelfHealLedger,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
    now: u64,
) -> Result<OwnerDamageResult, CarrierError> {
    if !casts_for_itself(runtime, proposal.issuer) {
        return Err(CarrierError::CreatureTargetMismatch);
    }
    let creature = std::str::from_utf8(runtime.current_live_creature_identity(proposal.issuer)?)
        .map_err(|_| CarrierError::CreatureTargetMismatch)?
        .to_owned();
    let heal = prepare(runtime, native, &creature, proposal)?;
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

/// The condition a monster chose to put on itself: its speed, its invisibility or another look.
/// The occurrence of the think is its replay key.
fn apply_condition(
    runtime: &mut ChannelRuntimeV1,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
    now: u64,
) -> Option<()> {
    if proposal.target != proposal.issuer {
        return None;
    }
    let creature = std::str::from_utf8(
        runtime
            .current_live_creature_identity(proposal.issuer)
            .ok()?,
    )
    .ok()?
    .to_owned();
    let row = native.creature_records(&creature).next()?;
    let closure = row.attack_definitions.as_ref()?;
    let (entry, records, profiles) = (proposal.entry_index, &closure.records, &closure.profiles);
    let (creature, content) = (&row.profile.target, native.source_digest());
    // Only a speed is reckoned from the base speed.
    let (definition, base_speed) = if let Ok(speed) =
        SelfSpeedSource::from_native(runtime, creature, entry, records, profiles, content)
    {
        let base = speed.base_speed();
        (speed.inner.definition, base)
    } else if let Ok(invisible) =
        SelfInvisibleSource::from_native(runtime, creature, entry, records, profiles, content)
    {
        (invisible.definition, 1)
    } else {
        let look = crate::creature_damage_spell::SpellSource::from_native_appearance_defense(
            creature, entry, records, profiles, content,
        )
        .ok()
        // One that changes everybody around the caster has its own owner (`plain_area.rs`).
        .filter(|look| !look.has_appearance_area())?;
        let mut looks = look.current_appearance_conditions(runtime, native).ok()?;
        (looks.pop()?, 1)
    };
    let digest = Sha256::digest(proposal.occurrence.id().as_str().as_bytes());
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest[..16]);
    runtime
        .commit_creature_self_condition(
            proposal.issuer,
            &definition,
            ApplicationFacts {
                now,
                base_speed,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: false,
                decision_root: &GameplayDecisionRoot::from_bytes(native.source_digest()),
                occurrence: DecisionOccurrenceId::from_bytes(occurrence),
            },
        )
        .ok()
}

/// Shows the authored effect of a cast on the caster's tile.
fn show_cast(
    runtime: &mut ChannelRuntimeV1,
    turn: &DefenceTurn<'_>,
    proposal: &ProfileAbilityProposal,
) {
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
    use crate::map::boot::BundleCollisionIndexExt;
    let NativeMovementCollisionIndex::Bundle(bundle) = turn.room.movement_cells().index() else {
        return;
    };
    let effect = runtime
        .current_live_creature_identity(proposal.issuer)
        .ok()
        .and_then(|key| std::str::from_utf8(key).ok())
        .and_then(|key| turn.native.creature_records(key).next())
        .and_then(|row| row.attack_definitions.as_ref())
        .and_then(|closure| cast_effect(&closure.profiles, &proposal.ability));
    let Some(effect) = effect else {
        return;
    };
    let Some(tile) = runtime
        .read_actor_position(proposal.issuer)
        .ok()
        .and_then(|at| super::native_callbacks::visual_position(at.position()))
    else {
        return;
    };
    let Ok(stamp) = runtime.issue_owner_work() else {
        return;
    };
    if let Some(cue) =
        crate::map::facts::CreatureVisualCue::effect(runtime, stamp, proposal.issuer, tile, effect)
    {
        bundle.map().facts.emit_creature_visual(runtime, cue);
    }
}

/// Whether every effect of `details` is only something to see.
pub(super) fn only_shows(details: &crate::content::ProjectV2AbilityDetails) -> bool {
    use crate::content::{ProjectV2AbilityEffect, ProjectV2InlineEffectOperation};
    !details.effects.is_empty()
        && details.variants.is_empty()
        && details.encounter.is_none()
        && details.effects.iter().all(|effect| {
            matches!(effect, ProjectV2AbilityEffect::Inline(inline)
                if matches!(inline.operation, ProjectV2InlineEffectOperation::PresentationOnly))
        })
}

/// Whether the defence `proposal` chose is an effect on its caster and nothing else. One with an
/// area has its own owner (`native_callbacks/plain_area.rs`).
fn shows_itself(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    proposal: &ProfileAbilityProposal,
) -> bool {
    use crate::content::ProjectV2AuthoringProfileData as Data;
    if proposal.target != proposal.issuer {
        return false;
    }
    runtime
        .current_live_creature_identity(proposal.issuer)
        .ok()
        .and_then(|key| std::str::from_utf8(key).ok())
        .and_then(|key| native.creature_records(key).next())
        .and_then(|row| row.attack_definitions.as_ref())
        .and_then(|closure| {
            closure
                .profiles
                .iter()
                .find(|profile| profile.target == proposal.ability)
        })
        .is_some_and(|profile| {
            matches!(&profile.data, Data::Ability(ability)
                if ability
                    .details
                    .as_deref()
                    .is_some_and(|details| details.area.is_none() && only_shows(details)))
        })
}

/// The magic effect an ability authors: on itself or on the one Effect it executes.
pub(super) fn cast_effect(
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

/// Casts the defence that the think of a player's creature chose.
pub(in crate::gameplay_transport) fn defend_companion(
    runtime: &mut ChannelRuntimeV1,
    ledger: &mut CreatureSelfHealLedger,
    turn: &DefenceTurn<'_>,
    proposal: &ProfileAbilityProposal,
) {
    let cast = match heal_companion(runtime, ledger, turn.native, proposal, turn.now) {
        Ok(result) => result.applied,
        Err(CarrierError::PlanConflict) => {
            apply_condition(runtime, turn.native, proposal, turn.now).is_some()
                || shows_itself(runtime, turn.native, proposal)
        }
        Err(_) => false,
    };
    if cast {
        show_cast(runtime, turn, proposal);
    }
}

/// The healing defence a player's creature chose, whatever its species.
fn heal_companion(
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::{apply, apply_condition, cast_effect, casts_for_itself};
    use crate::ai_think::profile_schedule::ScheduleList;
    use crate::content::ProjectV2AuthoringProfileData as Data;
    use crate::content::channel_content_pin::ChannelContentPin;
    use crate::content::native_gameplay::NativeGameplayState;
    use crate::creature_auto_attack::ProfileAbilityProposal;
    use crate::foundation::{
        CarrierError, ChannelId, ChannelRuntimeV1, CreatureSelfHealLedger, ExactActorRef,
        GameSessionId, MovementLocalPosition, NodeId, WorldId,
    };
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use oteryn_simulation_determinism::SemanticTimeMicros;

    const DEMON: &str = "oteryn:creature.demon";
    type TestResult = Result<(), String>;

    fn debug(error: impl std::fmt::Debug) -> String {
        format!("{error:?}")
    }

    fn id(seed: u8) -> [u8; 16] {
        let mut value = [seed; 16];
        value[6] = 0x70;
        value[8] = 0x80;
        value
    }

    /// The defence `entry` that a creature chose in its think `sequence`.
    fn proposal(
        native: &NativeGameplayState,
        creature: &str,
        issuer: ExactActorRef,
        entry: usize,
        sequence: u64,
    ) -> Result<ProfileAbilityProposal, String> {
        let row = native.creature_records(creature).next().ok_or("creature")?;
        let Some(Data::Behavior(behavior)) = row.behavior.as_ref().map(|row| &row.data) else {
            return Err("behaviour".into());
        };
        let placement = issuer
            .placement_identity()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let revisions = crate::ability::RevisionSet::new(
            "ruleset-1",
            "content-1",
            "world-1",
            "definition-r1",
            "sim-1",
        )
        .map_err(debug)?;
        Ok(ProfileAbilityProposal {
            issuer,
            target: issuer,
            ability: behavior
                .defenses
                .get(entry)
                .ok_or("defence")?
                .ability
                .clone(),
            list: ScheduleList::Defence,
            entry_index: entry,
            magnitude: None,
            range_tiles: 0,
            occurrence: crate::ability::AbilityOccurrence::new(
                &format!("ai-profile:{placement}:{sequence}:defence:{entry}"),
                revisions,
            )
            .map_err(debug)?,
            intent: crate::ability::AiAbilityAdapter::normalize("demon", &["demon"])
                .map_err(debug)?,
        })
    }

    #[test]
    fn monsters_and_a_players_creature_cast_their_defences_on_themselves() -> TestResult {
        let world = WorldId::decode(&id(1)).map_err(debug)?;
        let (controller, activated) =
            crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
        let generation = controller.active().ok_or("generation")?;
        let native = generation.native_gameplay().ok_or("native")?;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activated.frame_binding().digest(),
            [4; 32],
            (100, 100, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2)).map_err(debug)?,
            NodeId::decode(&id(3)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            16,
            pin,
        )
        .map_err(debug)?;
        let at = |x| MovementLocalPosition {
            x,
            y: 100,
            floor: 7,
        };
        let demon = runtime
            .admit_source_pinned_lab_creature(at(101), DEMON, 8200)
            .map_err(debug)?;
        let mut ledger = CreatureSelfHealLedger::default();
        let now = 1_000_000;

        // demon.lua: healing 180-250 and speed +320 for 5 seconds.
        let heal = proposal(native, DEMON, demon, 0, 5)?;
        runtime
            .set_test_creature_health(demon, 1000)
            .map_err(debug)?;
        let healed = apply(&mut runtime, &mut ledger, native, &heal, now).map_err(debug)?;
        assert!(healed.applied);
        assert!((1180..=1250).contains(&healed.health_after));
        let replay = apply(&mut runtime, &mut ledger, native, &heal, now).map_err(debug)?;
        assert!(!replay.applied);
        assert_eq!(
            runtime.live_creature_health(demon),
            u64::try_from(healed.health_after).ok()
        );

        let haste = proposal(native, DEMON, demon, 1, 6)?;
        assert!(matches!(
            apply(&mut runtime, &mut ledger, native, &haste, now),
            Err(CarrierError::PlanConflict)
        ));
        assert!(apply_condition(&mut runtime, native, &haste, now).is_some());
        let speed = |runtime: &ChannelRuntimeV1, now| {
            runtime
                .actor_active_speed_delta(demon, None, SemanticTimeMicros::from_micros(now))
                .map_err(debug)
        };
        // condition.cpp getFormulaValues draws a target between 0.66 and 1.32 times the base
        // speed above 40; the base 128 gives 98 to 156, so the haste may also slow it down.
        assert!((98 - 128..=157 - 128).contains(&speed(&runtime, now)?));
        assert_eq!(speed(&runtime, now + 5_000_000)?, 0);
        assert!(apply_condition(&mut runtime, native, &haste, now).is_none());

        let row = native.creature_records(DEMON).next().ok_or("Demon")?;
        let closure = row.attack_definitions.as_ref().ok_or("closure")?;
        // CONST_ME_MAGIC_BLUE and CONST_ME_MAGIC_RED.
        assert_eq!(cast_effect(&closure.profiles, &heal.ability), Some(13));
        assert_eq!(cast_effect(&closure.profiles, &haste.ability), Some(14));

        // jellyfish.lua: invisible for 10 seconds.
        const JELLYFISH: &str = "oteryn:creature.jellyfish";
        let jellyfish = runtime
            .admit_source_pinned_lab_creature(at(105), JELLYFISH, 55)
            .map_err(debug)?;
        let hide = proposal(native, JELLYFISH, jellyfish, 0, 7)?;
        assert!(apply_condition(&mut runtime, native, &hide, now).is_some());
        let states = crate::gameplay_transport::actor_spell::ChannelSpellStates::default();
        let hidden = |runtime: &ChannelRuntimeV1, now| {
            let now = SemanticTimeMicros::from_micros(now);
            states.native_actor_invisible(runtime, jellyfish, None, now)
        };
        assert_eq!(hidden(&runtime, now), Some(true));
        assert_eq!(hidden(&runtime, now + 10_000_000), Some(false));

        // vampire.lua: the look of a bat for 5 seconds.
        const VAMPIRE: &str = "oteryn:creature.vampire";
        let vampire = runtime
            .admit_source_pinned_lab_creature(at(106), VAMPIRE, 475)
            .map_err(debug)?;
        let change = proposal(native, VAMPIRE, vampire, 0, 8)?;
        assert!(apply_condition(&mut runtime, native, &change, now).is_some());
        let bat = native
            .spell_appearances()
            .and_then(|looks| looks.for_creature("oteryn:creature.bat", "definition-r1"))
            .ok_or("bat")?
            .look_type();
        let look = |now| {
            let owned = runtime.actor_conditions_at(vampire, None, now);
            owned.map(|owned| owned.outfit_at(now)).map_err(debug)
        };
        assert_eq!(look(now)?, Some(bat));
        assert_eq!(look(now + 5_000_000)?, None);

        // A creature that a player owns has its own turn, with the same defences.
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let session = GameSessionId::decode(&id(4)).map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let player = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(player, at(103))
            .map_err(debug)?;
        let owned = runtime
            .create_companion(player, session, DEMON, at(104), None, None, 0)
            .map_err(debug)?;
        let heal = proposal(native, DEMON, owned, 0, 5)?;
        assert!(matches!(
            apply(&mut runtime, &mut ledger, native, &heal, now),
            Err(CarrierError::CreatureTargetMismatch)
        ));
        let haste = proposal(native, DEMON, owned, 1, 6)?;
        assert!(!casts_for_itself(&runtime, owned));
        assert!(apply_condition(&mut runtime, native, &haste, now).is_some());
        let delta = runtime
            .actor_active_speed_delta(owned, None, SemanticTimeMicros::from_micros(now))
            .map_err(debug)?;
        assert!((98 - 128..=157 - 128).contains(&delta));
        Ok(())
    }
}
