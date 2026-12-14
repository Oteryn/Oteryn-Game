use super::{
    Dependencies, TestResult,
    charm_progression_fixtures::seed,
    death_ml_loss_composed_fixtures::production_generation_with_pin,
    fixture::{Harness, debug, id, run},
    guild_wire_fixtures::exchange,
    prepare_current_session,
};
use crate::domain::bestiary::BestiaryRace;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::charm::{CharmAssignDisposition, CharmUnlockDisposition};
use oteryn_protocol_oteryn::charm_progression::{
    self as wire, CharmProgressionAction, CharmProgressionOutcome, CharmProgressionReply,
};
use std::num::NonZeroU32;

async fn exchange_payload(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let ordinal = admitted.continuity.next_command_id;
    exchange(
        owner,
        admitted,
        ordinal,
        wire::COMMAND_TYPE_CHARM_PROGRESSION,
        payload,
    )
    .await
}

async fn reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    action: CharmProgressionAction,
) -> TestResult<CharmProgressionReply> {
    let payload = wire::encode_charm_progression_request(&action).map_err(debug)?;
    let (status, bytes) = exchange_payload(owner, admitted, &payload).await?;
    assert_eq!(status, CommandStatus::Accepted, "{action:?}");
    wire::decode_charm_progression_reply(&bytes).map_err(debug)
}

#[test]
fn p01_final_bestiary_kill_funds_dodge_and_only_current_actor_can_proc() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Bestiary and Dodge scenario panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED p01_final_bestiary_kill_funds_dodge_and_only_current_actor_can_proc"
    );
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "p01_journey", true, false).await?;
        prepare_current_session(&harness).await?;
        let races = crate::gameplay_transport::charm_progression::canonical_races()
            .ok_or("canonical Bestiary")?;
        let completing = races
            .iter()
            .find(|race| race.key() == "oteryn:creature.brachiodemon")
            .ok_or("Brachiodemon Bestiary entry")?;
        let mut challenging = races
            .iter()
            .filter(|race| race.final_kill_threshold() == 5_000 && race.key() != completing.key());
        let first = challenging.next().ok_or("first completed race")?;
        let second = challenging.next().ok_or("second completed race")?;
        // Use the fixture to create the historical receipts. The live writer
        // receives the unmodified source definition for the next kill.
        let almost = BestiaryRace::new(
            completing.key(),
            completing.definition_revision(),
            vec![200, 2_000, 4_999],
        )
        .map_err(debug)?;
        seed(&harness, &[first, second, &almost]).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) = production_generation_with_pin(world, "content-1")?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let dependencies = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = dependencies.owner(&harness, &authority);
        owner.active_generation = generation.active();
        dependencies.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(dependencies.actor)
            .map_err(debug)?;
        let current = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            dependencies.admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current fence")?;
        let mut admitted = dependencies.admitted;
        admitted.item_fence = Some(current.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                dependencies.actor,
                admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(current.character_id.as_bytes())
                        .map_err(debug)?,
                    current.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        let offer = crate::gameplay_transport::charm_progression::offered(
            PRODUCTION_OFFERED_CAPABILITIES,
            owner.charm_progression_available(),
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            &offer,
            &[1, wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1],
        )
        .ok_or("selection")?;

        use crate::durability::bestiary_progress::{
            BestiaryKillOccurrence, BestiaryKillOutcome, BestiaryKillRequest,
        };
        use oteryn_gameplay_progression::charm_effects::{
            CharmCategory, CharmEffectOutcome, CharmHook, CharmHookEvent, CharmMissingSystem,
            CharmResult,
        };
        use oteryn_simulation_determinism::{
            DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
        };

        let race = NonZeroU32::new(u32::try_from(
            races
                .iter()
                .filter(|entry| entry.key() < completing.key())
                .count()
                + 1,
        )?)
        .ok_or("race index")?;
        let entry = |snapshot: &CharmProgressionReply| {
            snapshot
                .bestiary
                .iter()
                .find(|entry| entry.race == race)
                .copied()
        };
        let before = reply(&owner, &mut admitted, CharmProgressionAction::Query).await?;
        let previous = entry(&before).ok_or("Bestiary entry before the final kill")?;
        // TibiaWiki, Template:Bestiary Table, challenging common creature.
        assert_eq!(previous.kill_thresholds, [200, 2_000, 5_000]);
        assert_eq!((previous.kill_count, previous.unlocked_stage()), (4_999, 2));
        assert_eq!(before.charms.charm_points_available, 200);

        let state = harness
            .root
            .read_character_progression(&authority, current.character_id)
            .await
            .map_err(debug)?
            .ok_or("Character progression")?;
        let request = BestiaryKillRequest {
            occurrence: BestiaryKillOccurrence::from_bytes(id(99)).map_err(debug)?,
            race: completing.clone(),
            context: state.context,
            policy_revision: state.policy_revision,
            reward_revision: state.reward_revision,
        };
        {
            let mut slot = owner.revision_sequencer.acquire(current.character_id).await;
            let credited = slot
                .commit_bestiary(
                    &harness.root,
                    &authority,
                    &harness.node,
                    current,
                    request.clone(),
                )
                .await
                .map_err(debug)?;
            let BestiaryKillOutcome::Committed(credited) = credited else {
                return Err(format!("final Bestiary defeat returned {credited:?}").into());
            };
            let replay = slot
                .commit_bestiary(&harness.root, &authority, &harness.node, current, request)
                .await
                .map_err(debug)?;
            assert_eq!(replay, BestiaryKillOutcome::AlreadyCommitted(credited));
        }

        let earned = reply(&owner, &mut admitted, CharmProgressionAction::Query).await?;
        let complete = entry(&earned).ok_or("completed Bestiary entry")?;
        assert_eq!((complete.kill_count, complete.unlocked_stage()), (5_000, 3));
        assert_eq!(earned.charms.charm_points_available, 300);
        let dodge_key = "oteryn:charm.dodge";
        let index = owner
            .imported_charms
            .catalogue()
            .definitions()
            .position(|definition| definition.key.as_str() == dodge_key)
            .ok_or("Dodge catalogue entry")?;
        let dodge = NonZeroU32::new(u32::try_from(index + 1)?).ok_or("Dodge wire ID")?;
        let unlocked = reply(
            &owner,
            &mut admitted,
            CharmProgressionAction::Unlock {
                charm: dodge,
                expected_stage: 0,
            },
        )
        .await?;
        assert_eq!(
            unlocked.outcome,
            CharmProgressionOutcome::Unlock(CharmUnlockDisposition::Unlocked)
        );
        assert_eq!(unlocked.charms.charm_points_available, 60);
        let assigned = reply(
            &owner,
            &mut admitted,
            CharmProgressionAction::Assign { charm: dodge, race },
        )
        .await?;
        assert_eq!(
            assigned.outcome,
            CharmProgressionOutcome::Assign(CharmAssignDisposition::Assigned)
        );
        assert_eq!(assigned.charms.charm_points_available, 60);
        assert_eq!(assigned.bestiary, earned.bestiary);
        let client_entry = assigned
            .charms
            .charms
            .iter()
            .find(|state| state.charm == dodge)
            .ok_or("equipped Dodge in reply")?;
        assert_eq!(
            (client_entry.unlocked_stage, client_entry.assigned_race),
            (1, Some(race))
        );
        let durable: (i64, i16, String) = sqlx::query_as(
            "SELECT p.kill_count, u.unlocked_stage, a.race_key
               FROM game_character_charm_assignments a
               JOIN game_character_charm_unlocks u USING (character_id, charm_key)
               JOIN game_character_bestiary_progress p USING (character_id, race_key)
              WHERE a.charm_key = $1",
        )
        .bind(dodge_key)
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(durable, (5_000, 1, completing.key().to_owned()));

        let mut runtime = owner.runtime.lock().await;
        use crate::foundation::MovementLocalPosition;
        use crate::gameplay_transport::attack::{
            ChannelAttackStates, charm_combat::source_vitals::CharmSourceVitals,
        };
        use crate::player_lethal::PlayerLethalVitals;
        use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
        use sha2::{Digest, Sha256};
        let mut states = owner.states.spell_states.lock().await;
        generation
            .active()
            .and_then(|active| active.native_gameplay())
            .ok_or("native Creature content")?
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let at = runtime
            .read_actor_position(dependencies.actor)
            .map_err(debug)?
            .position();
        let source = runtime
            .admit_source_pinned_lab_creature(
                MovementLocalPosition {
                    x: at.x + 1,
                    y: at.y,
                    floor: at.floor,
                },
                completing.key(),
                25_000,
            )
            .map_err(debug)?;
        runtime
            .install_creature_policy(source, completing.key())
            .map_err(debug)?;
        let decision_root =
            GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let draw_index = CharmHook::IncomingCreatureAttack.draw_ordinal() * 2
            + CharmCategory::Major.draw_ordinal();
        // TibiaWiki Dodge: grade 1 evades on 5% of eligible hits.
        let mut proc_occurrences = Vec::with_capacity(2);
        for sample in 0..1_000 {
            let stamp = format!("p01-native-dodge:{sample}");
            let digest = Sha256::new()
                .chain_update(b"oteryn.charm.source.v1")
                .chain_update(stamp.as_bytes())
                .finalize();
            let occurrence = DecisionOccurrenceId::from_bytes(digest[..16].try_into()?);
            let draw = deterministic_decision_u64(
                &decision_root,
                occurrence,
                "oteryn.charm.trigger.v1",
                draw_index,
            )
            .map_err(debug)?;
            if (u128::from(draw) * 10_000) >> 64 < 500 {
                proc_occurrences.push((occurrence, stamp));
                if proc_occurrences.len() == 2 {
                    break;
                }
            }
        }
        let [
            (occurrence, attack_stamp),
            (next_occurrence, next_attack_stamp),
        ] = proc_occurrences.as_slice()
        else {
            return Err("two distinct deterministic Dodge trigger occurrences required".into());
        };
        let outcomes = crate::gameplay_transport::attack::charm_combat::evaluate_event_category(
            &states,
            &runtime,
            owner.imported_charms,
            &decision_root,
            dependencies.actor,
            admitted.game_session_id,
            completing.key(),
            *occurrence,
            CharmHookEvent::IncomingCreatureAttack,
            CharmCategory::Major,
            true,
        );
        let [effect] = outcomes.as_slice() else {
            return Err(format!("assigned Dodge yielded {outcomes:?}").into());
        };
        assert_eq!(
            (effect.charm_key.as_str(), effect.stage, effect.result),
            (
                dodge_key,
                1,
                CharmResult::FailedClosed {
                    reason: CharmMissingSystem::IncomingCreatureDamage,
                    evaluated: CharmEffectOutcome::DodgeAttack,
                }
            )
        );

        let mut attack = ChannelAttackStates::default();
        assert!(
            CharmSourceVitals {
                states: &mut states,
                attack: &mut attack,
                catalogue: owner.imported_charms,
                root: decision_root.clone(),
            }
            .dodge_source_attack(
                &runtime,
                source,
                dependencies.actor,
                admitted.game_session_id,
                attack_stamp,
            )
        );

        // A subsequent resident of the actor slot cannot consume its predecessor's effect.
        runtime
            .remove_terminal_session(admitted.game_session_id, dependencies.actor)
            .map_err(debug)?;
        let successor = crate::foundation::GameSessionId::decode(&id(98)).map_err(debug)?;
        let reserved = runtime.reserve_fresh_session(successor).map_err(debug)?;
        let next_actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        assert_eq!(
            next_actor.actor_local_id(),
            dependencies.actor.actor_local_id()
        );
        assert!(next_actor.actor_local_generation() > dependencies.actor.actor_local_generation());
        runtime
            .bind_attacker_lease(
                next_actor,
                successor,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(current.character_id.as_bytes())
                        .map_err(debug)?,
                    current.character_lease_generation + 1,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .initialize_source_pinned_lab_player_position(
                next_actor,
                successor,
                MovementLocalPosition {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                },
            )
            .map_err(debug)?;
        states
            .initialize(
                &runtime,
                next_actor,
                successor,
                crate::gameplay_transport::actor_spell::tests::FACTS,
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            )
            .ok_or("initialize replacement player vitals")?;
        assert!(
            !CharmSourceVitals {
                states: &mut states,
                attack: &mut attack,
                catalogue: owner.imported_charms,
                root: decision_root.clone(),
            }
            .dodge_source_attack(
                &runtime,
                source,
                next_actor,
                successor,
                next_attack_stamp,
            )
        );
        let subsequent = crate::gameplay_transport::attack::charm_combat::evaluate_event_category(
            &states,
            &runtime,
            owner.imported_charms,
            &decision_root,
            next_actor,
            successor,
            completing.key(),
            *next_occurrence,
            CharmHookEvent::IncomingCreatureAttack,
            CharmCategory::Major,
            true,
        );
        assert!(
            subsequent.is_empty(),
            "stale Dodge affected a hit on the replacement resident"
        );
        Ok(())
    })
}
