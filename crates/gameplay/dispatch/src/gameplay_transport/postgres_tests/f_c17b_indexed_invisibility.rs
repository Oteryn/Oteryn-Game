use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_cosmetics};
use super::fixture::{Harness, debug, id, join_two, run};
use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::foundation::{
    ChannelContentPin, CharacterId, CharacterLease, GameSessionId, MessageType, WorldId,
    decode_wire_envelope,
};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_domain::domain::condition::ConflictKey;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};

use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::autowalk_fixtures::{read, send};
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::appearance_change::observation::{Observation, ObservationError};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, IDLE_LIVENESS,
    serve_admitted,
};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::actor_spell::{
    COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, STATE_DOMAIN_ACTOR_VITALS, decode_actor_vitals,
    decode_spell_cast_result, encode_spell_cast_intent,
};
use oteryn_protocol_oteryn::appearance::{EntityRef, Look};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, FoundationProtocolError, decode_command_result,
    decode_protocol_error, decode_state_delta, encode_client_command,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn indexed_invisibility_charges_once_hides_from_observers_and_expires() -> TestResult {
    run_case(
        Case::Indexed,
        "indexed_invisibility_charges_once_hides_from_observers_and_expires",
    )
}

#[test]
fn invisible_caster_resumes_after_lost_reply_with_original_expiry_and_payment() -> TestResult {
    run_case(
        Case::LostReply,
        "invisible_caster_resumes_after_lost_reply_with_original_expiry_and_payment",
    )
}

#[test]
fn indexed_invisibility_refuses_ineligible_vocation_without_spending_mana() -> TestResult {
    run_case(
        Case::Vocation,
        "indexed_invisibility_refuses_ineligible_vocation_without_spending_mana",
    )
}

#[test]
fn attack_and_targeted_spell_refuse_a_previously_visible_player() -> TestResult {
    run_case(
        Case::HiddenTarget,
        "attack_and_targeted_spell_refuse_a_previously_visible_player",
    )
}

#[derive(Clone, Copy)]
enum Case {
    HiddenTarget,
    Indexed,
    LostReply,
    Vocation,
}

const START: u64 = 10_000_000;
const MANA: u32 = 440;

fn run_case(case: Case, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| {
                scenario(admin, case).await?;
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "indexed invisibility thread panicked")?
        .map_err(Into::into)
}

async fn scenario(admin: String, case: Case) -> TestResult {
    let tag = match case {
        Case::HiddenTarget => "f_c17b_hidden_target",
        Case::Indexed => "f_c17b_indexed",
        Case::LostReply => "f_c17b_resume",
        Case::Vocation => "f_c17b_vocation",
    };
    let h = Harness::create_appearance(admin, tag).await?;
    prepare_current_session(&h).await?;
    let recovery = if matches!(case, Case::LostReply) {
        Some(RecoverySource::start(&h).await?)
    } else {
        None
    };
    h.seed_appearance_observer().await?;
    observer::admit(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let source = include_bytes!(
        "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
    );
    let mut cosmetics =
        crate::content::native_gameplay::test_support::cosmetics_fixture::cosmetics_test_packet();
    cosmetics["authoring"]["document"]["content_revision"] = "content-1".into();
    let (controller, pin) = production_generation_with_cosmetics(
        world,
        "content-1",
        Some(source),
        serde_json::to_vec(&cosmetics)?,
    )?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let room = pin.qualified_room();
    let cp = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, -7),
    );
    let mut deps =
        Dependencies::with_content_and_capacity(cp, room.clone(), native.spell_book().clone(), 3)?;
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    let (consumer, clock, _activation, _) = purchase_fixture::current(id(40));
    let premium = SpellPremiumCoordinator::new(consumer, Some(clock), None, Some(h.root.clone()));
    deps.combat_room = Some(room.clone());
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), session);
    let formula = native.training_formula().ok_or("training")?;
    let vocation = if matches!(case, Case::Vocation) {
        "paladin"
    } else {
        "druid"
    };
    let build =
        convert_vocation(formula, &DurableBuildState::default(), vocation).map_err(debug)?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: build.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    let CastFactsLoad::Ready { facts, .. } = load_character_cast_facts(
        &h.root,
        &authority,
        current_fence(&owner, session).await?.character_id,
    )
    .await
    else {
        return Err("durable caster facts".into());
    };
    assert_eq!(facts.level, 50);
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
            .ok_or("caster")?;
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    let spell = (1..=u32::try_from(native.spell_book().source_len())?)
        .filter_map(std::num::NonZeroU32::new)
        .find(|i| {
            native
                .spell_book()
                .indexed(*i)
                .is_some_and(|s| s.name.eq_ignore_ascii_case("Invisibility"))
        })
        .ok_or("spell index")?;
    let observer = observer::initialize(&deps, &owner).await?;
    let mut admitted = deps.admitted;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?;
    admitted.item_fence = item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = current_fence(&owner, session).await?;
    assert!(owner.track_restored(
        session,
        actor,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        fence
    ));
    let capabilities: &[u32] = match case {
        Case::HiddenTarget => &[6, 7, 17],
        _ => &[6, 7],
    };
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), capabilities)
            .ok_or("spell capabilities")?;

    let clock = NativeOwnerClock::new(&owner);
    clock.set(START);
    let (spell, target) = if matches!(case, Case::HiddenTarget) {
        let key = &native
            .spell_book()
            .spoken("exori vis")
            .ok_or("Energy Strike")?
            .spell
            .key;
        let strike = (1..=u32::try_from(native.spell_book().source_len())?)
            .filter_map(std::num::NonZeroU32::new)
            .find(|index| {
                native
                    .spell_book()
                    .indexed(*index)
                    .is_some_and(|spell| &spell.key == key)
            })
            .ok_or("indexed Energy Strike")?;
        (strike, SpellTarget::AttackTarget)
    } else {
        (spell, SpellTarget::None)
    };
    let payload = encode_spell_cast_intent(&SpellCastIntent {
        spell,
        target,
        aim_at_target: false,
    });
    match case {
        Case::HiddenTarget => {
            refuse_hidden_target(&h, &owner, admitted, observer, &payload).await?
        }
        Case::Indexed => {
            exercise_indexed_cast(&h, &owner, admitted, observer, &payload, &clock).await?
        }
        Case::LostReply => {
            resume_after_reply_loss(&owner, admitted, observer, &payload, &clock).await?
        }
        Case::Vocation => refuse_ineligible_vocation(&owner, admitted, observer, &payload).await?,
    }
    drop(clock);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn exercise_indexed_cast(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    observer: crate::foundation::ExactActorRef,
    payload: &[u8],
    clock: &NativeOwnerClock<'_>,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let session = admitted.game_session_id;
    let observer_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let entity = EntityRef {
        identity: actor.placement_identity(),
        generation: actor.actor_local_generation(),
    };
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("starting vitals")?
        .1;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let driving = async {
        wait_for_snapshot(&mut client).await?;
        let command = admitted.continuity.next_command_id;
        send(
            &mut client,
            command,
            COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            payload,
        )
        .await?;
        let (status, reply) = cast_reply(&mut client, command).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_spell_cast_result(&reply).map_err(debug)?,
            SpellCastDisposition::Cast
        );

        // TibiaWiki Invisible (https://tibia.fandom.com/wiki/Invisible) gives 440 mana.
        let paid = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("paid vitals")?
            .1;
        assert_eq!(paid.mana, before.mana - MANA);
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            assert_ne!(envelope.message_type(), MessageType::CommandResult);
            if envelope.message_type() == MessageType::StateDelta {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_ACTOR_VITALS {
                    assert_eq!(decode_actor_vitals(delta.payload).map_err(debug)?, paid);
                    break;
                }
            }
        }
        let own = project_appearance(owner, actor, session, true, entity).await?;
        assert!(
            matches!(own.bindings.as_slice(), [binding] if matches!(binding.look, Look::Outfit { .. }))
        );

        send(
            &mut client,
            command,
            COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            payload,
        )
        .await?;
        assert_eq!(
            cast_reply(&mut client, command).await?.0,
            CommandStatus::DuplicateReplay
        );
        send(
            &mut client,
            command + 1,
            COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            payload,
        )
        .await?;
        let (status, reply) = cast_reply(&mut client, command + 1).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_spell_cast_result(&reply).map_err(debug)?,
            SpellCastDisposition::CoolingDown
        );
        assert_eq!(
            owner
                .observe_vitals(actor, session)
                .await
                .ok_or("repeat vitals")?
                .1,
            paid
        );

        // The wire command just returned its foreground holder. Wait for a
        // background turn before attempting the real shutdown checkpoint.
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                maintain_holder_for_retry(owner).await?;
                if owner.root.background_holder_ready()
                    && owner.write_due_last_positions(true).await == 0
                {
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
                tokio::task::yield_now().await;
            }
        })
        .await??;
        let saved_mana: i32 = sqlx::query_scalar(
                    "SELECT mana FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
                ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(saved_mana, i32::try_from(paid.mana)?);
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let conditions = &states
                .get(&runtime, actor, session)
                .ok_or("caster")?
                .conditions;
            assert_eq!(
                conditions
                    .get(ConflictKey::Invisible)
                    .ok_or("active invisibility")?
                    .started_at(),
                START
            );
        }

        // Crystal 201189f8, data/scripts/spells/support/invisible.lua:5-7, sets 200 seconds.
        // Both observer capability combinations use the same expiry.
        clock.set(START + 199_999_999);
        for empty_outfit in [false, true] {
            let hidden =
                project_appearance(owner, observer, observer_session, empty_outfit, entity).await?;
            assert!(hidden.bindings.is_empty());
        }
        assert_eq!(
            owner
                .attack_target(observer, observer_session, 1, Some(entity))
                .await,
            oteryn_protocol_oteryn::attack::AttackIntentDisposition::TargetNotVisible,
        );
        clock.set(START + 200_000_000);
        let restored = project_appearance(owner, observer, observer_session, true, entity).await?;
        assert_eq!(restored.bindings.len(), 1);
        assert_eq!(restored.bindings[0].entity, entity);
        assert_eq!(restored.bindings[0].look, own.bindings[0].look);
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            states
                .get_mut(&runtime, actor, session)
                .ok_or("caster")?
                .restore_saved_vitals(paid.health, MANA - 1);
        }
        send(
            &mut client,
            command + 2,
            COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            payload,
        )
        .await?;
        let (status, reply) = cast_reply(&mut client, command + 2).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_spell_cast_result(&reply).map_err(debug)?,
            SpellCastDisposition::NotEnoughMana
        );
        assert_eq!(
            owner
                .observe_vitals(actor, session)
                .await
                .ok_or("refused vitals")?
                .1
                .mana,
            MANA - 1
        );
        let still_visible =
            project_appearance(owner, observer, observer_session, true, entity).await?;
        assert_eq!(still_visible.bindings.len(), 1);
        assert_eq!(still_visible.bindings[0].look, restored.bindings[0].look);
        client.shutdown().await?;
        Ok(())
    };
    let (_, result): (_, TestResult) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
    result
}

async fn maintain_holder_for_retry(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    use crate::durability::DurabilityError;
    match owner.root.await_ready().await {
        Ok(()) | Err(DurabilityError::HolderBusy(_) | DurabilityError::RootNotReady) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

async fn project_appearance(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    observer: crate::foundation::ExactActorRef,
    session: GameSessionId,
    empty_outfit: bool,
    entity: EntityRef,
) -> TestResult<Observation> {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            maintain_holder_for_retry(owner).await?;
            match owner
                .appearance_observation_projected_result(
                    observer,
                    session,
                    empty_outfit,
                    vec![entity],
                    false,
                )
                .await
            {
                Ok(observation) => return Ok(observation),
                Err(ObservationError::HolderBusy | ObservationError::Changed { .. }) => {
                    tokio::task::yield_now().await;
                }
                Err(error) => return Err(debug(error).into()),
            }
        }
    })
    .await?
}

async fn resume_after_reply_loss(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    observer: crate::foundation::ExactActorRef,
    payload: &[u8],
    clock: &NativeOwnerClock<'_>,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let session = admitted.game_session_id;
    let command = admitted.continuity.next_command_id;
    let target = EntityRef {
        identity: actor.placement_identity(),
        generation: actor.actor_local_generation(),
    };
    let assert_visibility = async |visible| -> TestResult {
        let view = owner
            .observe_visible_entities(observer)
            .await
            .ok_or("observer entities")?;
        assert_eq!(
            view.entities.iter().any(|entity| {
                entity.identity == target.identity && entity.generation == target.generation
            }),
            visible
        );
        Ok(())
    };
    let mana = async || -> TestResult<u32> {
        Ok(owner
            .observe_vitals(actor, session)
            .await
            .ok_or("caster vitals")?
            .1
            .mana)
    };
    let initial_mana = mana().await?;
    assert_visibility(true).await?;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let driving = async {
        wait_for_snapshot(&mut client).await?;
        send(
            &mut client,
            command,
            COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            payload,
        )
        .await?;
        // The transport consumes the terminal frame but loses it before delivery to the client.
        assert_eq!(
            cast_reply(&mut client, command).await?.0,
            CommandStatus::Accepted
        );
        client.shutdown().await?;
        Ok(())
    };
    let (end, result): (_, TestResult) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
    result?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("original cast transport ended with {end:?}").into());
    };
    assert_eq!(lost.continuity.next_command_id, command + 1);
    assert_eq!(mana().await?, initial_mana - MANA);
    assert_visibility(false).await?;
    owner.root.await_ready().await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    assert_visibility(false).await?;

    let token = RecoverySource::token(81)?;
    let resumed = resume_same_session(
        owner,
        session,
        &token,
        81,
        lost.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(resumed.runtime_actor, Some(actor));
    let generation = resumed.continuity.connection_generation;
    assert_eq!(generation, lost.continuity.connection_generation + 1);
    assert_eq!(resumed.continuity.next_command_id, command + 1);
    assert_visibility(false).await?;

    // The spell is off cooldown but has most of its original duration left.
    clock.set(START + 5_000_000);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS);
    let driving = async {
        wait_for_snapshot(&mut client).await?;
        let duplicate = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: command,
                command_type: COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                payload,
            },
        )?;
        crate::gameplay_transport::tcp_tls::write_frame(&mut client, &duplicate).await?;
        let (status, reply) = cast_reply(&mut client, command).await?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        assert_eq!(
            decode_spell_cast_result(&reply).map_err(debug)?,
            SpellCastDisposition::Cast
        );
        assert_eq!(mana().await?, initial_mana - MANA);

        // The original generation tries a new command ID after the spell's cooldown.
        send(
            &mut client,
            command + 1,
            COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            payload,
        )
        .await?;
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            assert_ne!(envelope.message_type(), MessageType::CommandResult);
            if envelope.message_type() == MessageType::ProtocolError {
                assert_eq!(
                    decode_protocol_error(envelope.payload())
                        .map_err(debug)?
                        .error_code,
                    FoundationProtocolError::StaleConnectionGeneration.code(),
                );
                break;
            }
        }
        Ok(())
    };
    let (_, result): (_, TestResult) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
    result?;
    assert_eq!(mana().await?, initial_mana - MANA);
    clock.set(START + 199_999_999);
    assert_visibility(false).await?;
    clock.set(START + 200_000_000);
    assert_visibility(true).await
}

async fn refuse_hidden_target(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    target_actor: crate::foundation::ExactActorRef,
    spell_payload: &[u8],
) -> TestResult {
    use oteryn_gameplay_domain::domain::condition::ConditionValues;
    use oteryn_gameplay_foundation::foundation::condition::{
        ApplicationFacts, ConditionDefinition,
    };
    use oteryn_protocol_oteryn::attack::{
        AttackIntentDisposition, COMMAND_TYPE_ATTACK_TARGET_INTENT, FightModes,
        decode_attack_intent_result, encode_attack_target_intent,
    };
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

    let actor = admitted.runtime_actor.ok_or("caster")?;
    let session = admitted.game_session_id;
    let peer_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let target = EntityRef {
        identity: target_actor.placement_identity(),
        generation: target_actor.actor_local_generation(),
    };
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
        .bind(id(42).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'pvp-live-fixture')")
        .bind(id(42).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(101).as_slice()).execute(&h.pool).await?;
    {
        let runtime = owner.runtime.lock().await;
        let mut attack = owner.states.attack.lock().await;
        assert!(attack.set_modes(
            &runtime,
            actor,
            session,
            FightModes {
                secure: false,
                ..FightModes::DEFAULT
            }
        ));
        assert_eq!(
            attack.set_target(
                &runtime,
                owner.rooms().gate_attack_target(),
                actor,
                session,
                owner.owner_now(),
                Some(target),
                1,
            ),
            AttackIntentDisposition::Ok
        );
    }

    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("attacker vitals")?;
    {
        let mut runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let stamp = runtime.issue_owner_work().map_err(debug)?;
        let base_speed = states
            .get(&runtime, target_actor, peer_session)
            .ok_or("peer")?
            .owned_base_speed();
        // Crystal 201189f8, data/scripts/spells/support/invisible.lua:5-7.
        let definition = ConditionDefinition::new(
            "fixture:source.invisibility",
            1,
            ConditionValues::Invisible {
                duration_ms: 200_000,
            },
        )
        .ok_or("invisibility definition")?;
        assert!(states.install_owned_player_self_use_test_condition(
            &runtime,
            runtime.owner_fence().map_err(debug)?,
            stamp,
            target_actor,
            peer_session,
            &definition,
            &ApplicationFacts {
                now: owner.owner_now().get(),
                base_speed: u16::try_from(base_speed)?,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &GameplayDecisionRoot::from_bytes(
                    runtime.content_pin().server_artifact_digest()
                ),
                occurrence: DecisionOccurrenceId::from_bytes(target.identity),
            },
        ));
    }

    let peer_before = owner
        .observe_vitals(target_actor, peer_session)
        .await
        .ok_or("peer vitals")?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let driving = async {
        wait_for_snapshot(&mut client).await?;
        let command = admitted.continuity.next_command_id;
        let attack = encode_attack_target_intent(Some(&target)).map_err(debug)?;
        send(
            &mut client,
            command,
            COMMAND_TYPE_ATTACK_TARGET_INTENT,
            &attack,
        )
        .await?;
        let (_, reply) = cast_reply(&mut client, command).await?;
        assert_eq!(
            decode_attack_intent_result(&reply).map_err(debug)?,
            AttackIntentDisposition::TargetNotVisible
        );

        send(
            &mut client,
            command + 1,
            COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            spell_payload,
        )
        .await?;
        let (status, reply) = cast_reply(&mut client, command + 1).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_spell_cast_result(&reply).map_err(debug)?,
            SpellCastDisposition::TargetRequired
        );
        assert_eq!(owner.observe_vitals(actor, session).await, Some(before));
        assert_eq!(
            owner.observe_vitals(target_actor, peer_session).await,
            Some(peer_before)
        );
        client.shutdown().await?;
        Ok(())
    };
    let (_, result): (_, TestResult) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
    result
}

async fn refuse_ineligible_vocation(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    observer: crate::foundation::ExactActorRef,
    payload: &[u8],
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let session = admitted.game_session_id;
    let starting = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("starting vitals")?;
    assert!(
        starting.1.mana >= MANA,
        "the only failed prerequisite is vocation"
    );

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let driving = async {
        wait_for_snapshot(&mut client).await?;
        let first = admitted.continuity.next_command_id;
        // TibiaWiki Invisible lists druids and sorcerers, including their promotions.
        for id in [first, first + 1] {
            send(
                &mut client,
                id,
                COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                payload,
            )
            .await?;
            let (status, reply) = cast_reply(&mut client, id).await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                decode_spell_cast_result(&reply).map_err(debug)?,
                SpellCastDisposition::NotAvailable
            );
            assert_eq!(owner.observe_vitals(actor, session).await, Some(starting));
            let view = owner
                .observe_visible_entities(observer)
                .await
                .ok_or("observer entities")?;
            assert!(view.entities.iter().any(|entity| {
                entity.identity == actor.placement_identity()
                    && entity.generation == actor.actor_local_generation()
            }));
        }
        client.shutdown().await?;
        Ok(())
    };
    let (_, result): (_, TestResult) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serving, driving)).await?;
    result
}

async fn wait_for_snapshot(client: &mut DuplexStream) -> TestResult {
    loop {
        if decode_wire_envelope(&read(client).await?)
            .map_err(debug)?
            .message_type()
            == MessageType::SnapshotCommit
        {
            return Ok(());
        }
    }
}

async fn cast_reply(
    client: &mut DuplexStream,
    command: u64,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}
