use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::autowalk_fixtures::{read, send};
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, join_two};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::pvp_live_fixtures::wait_for_login_protection_to_expire;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::bestiary_postgres_harness::{configured_admin, runtime};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelContentPin, CharacterLease, FoundationProtocolError,
    GameSessionId, MessageType, MovementLocalPosition, RuntimeScopeRefV1, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::write_frame;
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of, native_cue_offer};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_protocol_error,
    decode_state_delta, encode_client_command, presentation as wire,
};
use oteryn_protocol_oteryn::{actor_spell, attack, pvp_expert};
use std::{num::NonZeroU32, time::Duration};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn refused_damaging_cast_does_not_publish_a_combat_cue() -> TestResult {
    scenario(Case::Refused)
}

#[test]
fn lost_cast_ack_resumes_without_new_damage_or_cues_and_fences_stale_replay() -> TestResult {
    scenario(Case::LostAck)
}

#[test]
fn rolled_back_cast_commit_publishes_no_damage_or_success_cues() -> TestResult {
    scenario(Case::CommitFailure)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Refused,
    LostAck,
    CommitFailure,
}

fn scenario(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("cast-presentation", move || {
        let admin = configured_admin().ok_or("PostgreSQL admin route")?;
        let rt = runtime()?;
        let h = rt.block_on(Harness::create_with_admission_seed(
            admin,
            "add0023_cast",
            false,
            false,
        ))?;
        let exercise = async {
            let h = &h;
            let recovery = if case == Case::LostAck {
                let source = RecoverySource::start(h).await?;
                prepare_owned_session(h).await?;
                Some(source)
            } else {
                prepare_current_session(h).await?;
                None
            };
            h.seed_pvp_target().await?;
            observer::admit(h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let source = include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            );

            let (controller, pin) =
                production_generation_with_source(world, "content-1", Some(source))?;
            let active = controller.active().ok_or("active generation")?;
            let native = active.native_gameplay().ok_or("native gameplay")?;
            let room = pin.qualified_room().clone();
            let floor = -7;
            let cp = ChannelContentPin::from_activation(
                world,
                1,
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                room.frame_binding().digest(),
                room.map_revision_digest(),
                (2, 11, floor),
            );
            let mut deps =
                Dependencies::with_content(cp, room.clone(), native.spell_book().clone())?;
            deps.combat_room = Some(room);
            let mut owner = deps.owner(h, &authority);
            owner.active_generation = Some(active);
            let _clock = owner.freeze_owner_clock_for_test();
            if let Some(recovery) = recovery.as_ref() {
                owner.evidence = &recovery.evidence;
            }
            let (declared, world_offer): (&[u32], &[_]) = if case == Case::LostAck {
                // The route fixture uses the item-view offer. Resume revalidates
                // the original required set against that same offer.
                (&[], owner.offered_capabilities())
            } else {
                (
                    &[11, 30],
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                )
            };
            owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
                declared,
                RuntimeScopeRefV1::channel(world, deps.admitted.channel_id),
                1,
                "policy-1",
                world_offer,
            )
            .map_err(debug)?;
            let mut admitted = deps.admitted;
            let actor = deps.actor;
            let session = admitted.game_session_id;
            owner.admit_progression_session(&mut admitted).await;
            let progression = owner.progression_binding(session).ok_or("progression")?;
            let formula = native.training_formula().ok_or("formula")?;
            let druid =
                convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
            h.root
                .commit_character_build(
                    &authority,
                    &h.node,
                    current_fence(&owner, session).await?,
                    BuildChangeRequest {
                        occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                        cause: BuildCause::VocationChoice,
                        before: DurableBuildState::default(),
                        after: druid.clone(),
                        pruned_stance: None,
                    },
                    formula,
                )
                .await
                .map_err(debug)?;
            h.root
                .commit_character_experience(
                    &authority,
                    &h.node,
                    current_fence(&owner, session).await?,
                    ExperienceAwardRequest {
                        occurrence: ExperienceRewardOccurrence::from_bytes(id(91))
                            .map_err(debug)?,
                        amount: oteryn_simulation_determinism::ExactI64::new(98_800),
                        context: progression.context.clone(),
                        policy_revision: progression.policy_revision.clone(),
                        reward_revision: progression.reward_revision.clone(),
                        policy: progression.policy.clone(),
                    },
                )
                .await
                .map_err(debug)?;
            {
                let mut runtime = deps.runtime.lock().await;
                runtime
                    .initialize_first_entry_position(actor)
                    .map_err(debug)?;
                runtime
                    .bind_attacker_lease(
                        actor,
                        session,
                        CharacterLease::new(
                            crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                            2,
                        )
                        .map_err(debug)?,
                    )
                    .map_err(debug)?;
                let mut states = owner.states.spell_states.lock().await;
                assert!(
                    states
                        .initialize(
                            &runtime,
                            actor,
                            session,
                            crate::spell::cast::CharacterCastFacts {
                                level: 20,
                                ..crate::gameplay_transport::actor_spell::tests::FACTS
                            },
                            (0, 0),
                            owner.owner_now()
                        )
                        .is_some()
                );
                assert!(states.load_owned_build(&runtime, actor, session, &druid));
                states
                    .get_mut(&runtime, actor, session)
                    .ok_or("caster")?
                    .enable_owned_training(&druid, formula)
                    .map_err(debug)?;
            }
            let target = observer::initialize(&deps, &owner).await?;
            let target_session = GameSessionId::decode(&id(110)).map_err(debug)?;
            {
                let mut runtime = deps.runtime.lock().await;
                let before = runtime.read_actor_position(target).map_err(debug)?;
                runtime
                    .borrow_movement_position()
                    .commit_cardinal(before, MovementLocalPosition { x: 2, y: 12, floor })
                    .map_err(debug)?;
            }
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1),(encode($2,'hex')::uuid,1)").bind(id(41).as_slice()).bind(id(101).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')").bind(id(42).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'pvp-live-fixture')").bind(id(42).as_slice()).bind(2_i16).execute(&h.pool).await?;

            wait_for_login_protection_to_expire(&h.pool, session).await?;
            wait_for_login_protection_to_expire(&h.pool, target_session).await?;
            let offered = native_cue_offer::offered(
                if case == Case::Refused {
                    world_offer
                } else {
                    owner.offered_capabilities()
                },
                true,
            );
            let mut requested = vec![4, 6, 7, wire::CAPABILITY_PRESENTATION_V1];
            if case == Case::LostAck {
                requested.extend_from_slice(owner.required_capabilities.effective());
            }
            if case == Case::Refused {
                requested.push(actor_spell::CAPABILITY_SPELL_AIM_MODE_V1);
            }
            requested.sort_unstable();
            requested.dedup();
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(&offered, &requested)
                    .ok_or("cast and presentation capabilities")?;
            assert_eq!(
                admitted.continuity.selected_capabilities.as_slice(),
                requested
            );
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.item_fence = item_fence_of(
                FreshAdmissionStore::from_root(h.root.clone())
                    .current_session(session)
                    .await?,
            );
            assert_eq!(
                owner
                    .expert_fight_modes(
                        actor,
                        session,
                        1,
                        pvp_expert::ExpertFightModes {
                            modes: attack::FightModes {
                                secure: false,
                                ..attack::FightModes::DEFAULT
                            },
                            expert: pvp_expert::ExpertMode::RedFist,
                        }
                    )
                    .await?,
                attack::AttackIntentDisposition::Ok,
            );
            let spell = (1..=u32::try_from(deps.spells.source_len())?)
                .filter_map(NonZeroU32::new)
                .find(|index| {
                    deps.spells
                        .indexed(*index)
                        .is_some_and(|spell| spell.key == "candidate:spell/flame_strike")
                })
                .ok_or("qualified test spell")?;
            let intent = actor_spell::SpellCastIntent {
                spell,
                aim_at_target: true,
                target: actor_spell::SpellTarget::Position(actor_spell::SpellTargetPosition {
                    x: 2,
                    y: 12,
                    floor: 7,
                }),
            };
            let refused =
                actor_spell::encode_aimed_spell_cast_intent(&actor_spell::AimedSpellCastIntent {
                    intent: actor_spell::SpellCastIntent {
                        aim_at_target: false,
                        ..intent
                    },
                    aim_mode: Some(actor_spell::SpellAimMode::Cursor),
                })
                .map_err(debug)?;
            if case == Case::LostAck {
                lost_ack(
                    h,
                    &owner,
                    admitted,
                    &actor_spell::encode_spell_cast_intent(&intent),
                )
                .await?;
                eprintln!(
                    "POSTGRES_CASE_COMPLETED lost_cast_ack_resumes_without_new_damage_or_cues_and_fences_stale_replay"
                );
                return Ok(());
            }
            if case == Case::CommitFailure {
                failed_commit(
                    h,
                    &owner,
                    admitted,
                    &actor_spell::encode_spell_cast_intent(&intent),
                )
                .await?;
                eprintln!(
                    "POSTGRES_CASE_COMPLETED rolled_back_cast_commit_publishes_no_damage_or_success_cues"
                );
                return Ok(());
            }
            assert_eq!(
                actor_spell::decode_spell_cast_intent_selected(&requested, &refused)
                    .map_err(debug)?,
                intent,
            );
            fill_pvp_aggression(h, &owner, actor).await?;
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let driving = async {
                snapshot(&mut client).await?;
                let first = admitted.continuity.next_command_id;
                send(
                    &mut client,
                    first,
                    actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                    &refused,
                )
                .await?;
                let mut cues = Vec::new();
                result(&mut client, first, CommandStatus::Rejected, &mut cues).await?;
                // A subsequent command brackets the presentation refresh after the first result.
                send(
                    &mut client,
                    first + 1,
                    actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                    &refused,
                )
                .await?;
                result(&mut client, first + 1, CommandStatus::Rejected, &mut cues).await?;
                client.shutdown().await?;
                loop {
                    match read(&mut client).await {
                        Ok(frame) => {
                            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                            if envelope.message_type() == MessageType::StateDelta {
                                collect_cues(envelope.payload(), &mut cues)?;
                            }
                        }
                        Err(error)
                            if error.downcast_ref::<std::io::Error>().is_some_and(|error| {
                                error.kind() == std::io::ErrorKind::UnexpectedEof
                            }) =>
                        {
                            break;
                        }
                        Err(error) => return Err(error),
                    }
                }
                Ok::<_, Box<dyn std::error::Error>>(cues)
            };
            let serving = async {
                let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
                drop(server);
                end
            };
            let (_, cues) =
                tokio::time::timeout(Duration::from_secs(40), join_two(serving, driving)).await?;
            let cues = cues?;
            let damage: Vec<i32> =
                sqlx::query_scalar("SELECT damage FROM game_character_pvp_harm ORDER BY ordinal")
                    .fetch_all(&h.pool)
                    .await?;
            let staged_harm: bool = sqlx::query_scalar("SELECT is_called FROM add0023_staged_harm")
                .fetch_one(&h.pool)
                .await?;
            assert!(staged_harm, "refused cast must reach the PvP harm writer");
            assert!(
                damage.is_empty(),
                "refused cast committed damage: {damage:?}"
            );
            assert!(
                cues.is_empty(),
                "refused cast published presentation: {cues:?}"
            );
            eprintln!(
                "POSTGRES_CASE_COMPLETED refused_damaging_cast_does_not_publish_a_combat_cue"
            );
            Ok(())
        };
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.block_on(exercise)));
        rt.block_on(h.cleanup())?;
        result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

// The late PvP write refuses a new aggression entry after staging the damage and cues.
async fn fill_pvp_aggression(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    let scope = owner
        .runtime
        .lock()
        .await
        .binding()
        .scope_generation()
        .get()
        .to_string();
    let count = sqlx::query(
        "WITH peers AS (
            INSERT INTO game_character_roots
                (character_id,account_id,world_id,lifecycle,character_revision,profile_revision,
                 ruleset_revision,content_revision,starter_template_revision,name,sex,creation_vocation)
            SELECT ('f0000000-0000-7000-8000-' || lpad(n::text,12,'0'))::uuid,
                   account_id,world_id,1,1,profile_revision,ruleset_revision,content_revision,
                   starter_template_revision,'Fixture Peer ' || chr(65+(n-1)/26) || chr(65+(n-1)%26),2,'knight'
            FROM game_character_roots CROSS JOIN generate_series(1,64) AS n
            WHERE character_id=encode($1,'hex')::uuid
            RETURNING character_id
         )
         INSERT INTO game_character_pvp_aggression
            (attacker,target,until_at,scope_generation,attacker_placement,target_placement)
         SELECT encode($2,'hex')::uuid, character_id, 'infinity', $3::text::numeric, $4, uuid_send(character_id)
         FROM peers",
    )
    .bind(id(101).as_slice())
    .bind(id(41).as_slice())
    .bind(scope)
    .bind(actor.placement_identity().as_slice())
    .execute(&h.pool)
    .await?;
    assert_eq!(count.rows_affected(), 64);
    // Sequence updates survive rollback and identify the actual late refusal path.
    sqlx::raw_sql(
        "CREATE SEQUENCE add0023_staged_harm;
         CREATE FUNCTION add0023_mark_staged_harm() RETURNS trigger LANGUAGE plpgsql
             SECURITY DEFINER SET search_path = public, pg_temp AS $$
         BEGIN
             PERFORM nextval('add0023_staged_harm');
             RETURN NEW;
         END; $$;
         CREATE TRIGGER add0023_harm_writer
         BEFORE UPDATE OF white_skull_until ON game_character_pvp_state
         FOR EACH ROW EXECUTE FUNCTION add0023_mark_staged_harm();",
    )
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn result(
    client: &mut DuplexStream,
    command_id: u64,
    status: CommandStatus,
    cues: &mut Vec<wire::PresentationEvent>,
) -> TestResult {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::StateDelta => collect_cues(envelope.payload(), cues)?,
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!((result.command_id, result.status), (command_id, status));
                let expected = if matches!(
                    status,
                    CommandStatus::Accepted | CommandStatus::DuplicateReplay
                ) {
                    actor_spell::SpellCastDisposition::Cast
                } else {
                    actor_spell::SpellCastDisposition::Rejected
                };
                assert_eq!(
                    actor_spell::decode_spell_cast_result(result.payload).map_err(debug)?,
                    expected
                );
                return Ok(());
            }
            _ => {}
        }
    }
}

async fn lost_ack(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payload: &[u8],
) -> TestResult {
    let cast = actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT;
    let command_id = admitted.continuity.next_command_id;
    let generation = admitted.continuity.connection_generation;
    let frame = |generation| {
        encode_client_command(
            generation,
            &ClientCommandValue {
                command_id,
                command_type: cast,
                payload,
            },
        )
    };
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let abandon = async move {
        snapshot(&mut client).await?;
        write_frame(&mut client, &frame(generation)?).await?;
        // Read the durable receipt independently of the connection's unread action ACK.
        let damage = loop {
            if let Some(damage) =
                sqlx::query_scalar::<_, i32>("SELECT damage FROM game_character_pvp_harm LIMIT 1")
                    .fetch_optional(&h.pool)
                    .await?
            {
                break damage;
            }
            tokio::task::yield_now().await;
        };
        Ok::<_, Box<dyn std::error::Error>>(damage)
    };
    let (end, outcome) = tokio::time::timeout(
        Duration::from_secs(40),
        join_two(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
            abandon,
        ),
    )
    .await?;
    let damage = outcome?;
    assert!(damage > 0);
    let ConnectionEnd::AdmittedThenDisconnected(disconnected) = end else {
        return Err(format!("expected the lost cast connection to disconnect, got {end:?}").into());
    };
    assert_eq!(
        owner.lose_control(disconnected, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(2)?;
    let resumed = owner
        .resume(ResumeAttempt {
            game_session_id: admitted.game_session_id,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
            last_applied_server_sequence: admitted.continuity.server_sequence,
            supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })
        .await
        .map_err(debug)?;
    let resumed_generation = resumed.continuity.connection_generation;
    assert_eq!(resumed_generation, generation + 1);
    assert_eq!(resumed.continuity.next_command_id, command_id + 1);

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let replay = async {
        snapshot(&mut client).await?;
        write_frame(&mut client, &frame(resumed_generation)?).await?;
        let mut cues = Vec::new();
        result(
            &mut client,
            command_id,
            CommandStatus::DuplicateReplay,
            &mut cues,
        )
        .await?;
        write_frame(&mut client, &frame(generation)?).await?;
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::ProtocolError => {
                    let error = decode_protocol_error(envelope.payload()).map_err(debug)?;
                    assert_eq!(
                        error.error_code,
                        FoundationProtocolError::StaleConnectionGeneration.code()
                    );
                    break;
                }
                MessageType::StateDelta => collect_cues(envelope.payload(), &mut cues)?,
                other => assert_ne!(
                    other,
                    MessageType::CommandResult,
                    "stale command received an ACK"
                ),
            }
        }
        assert!(
            cues.is_empty(),
            "resume or replay duplicated the cast cues: {cues:?}"
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, outcome) = tokio::time::timeout(
        Duration::from_secs(40),
        join_two(
            serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS),
            replay,
        ),
    )
    .await?;
    outcome?;
    let stored: Vec<i32> = sqlx::query_scalar("SELECT damage FROM game_character_pvp_harm LIMIT 2")
        .fetch_all(&h.pool)
        .await?;
    assert_eq!(stored, [damage]);
    Ok(())
}

async fn snapshot(client: &mut DuplexStream) -> TestResult {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotCommit {
            return Ok(());
        }
    }
}

fn collect_cues(payload: &[u8], cues: &mut Vec<wire::PresentationEvent>) -> TestResult {
    let delta = decode_state_delta(payload).map_err(debug)?;
    if delta.domain_id == wire::STATE_DOMAIN_WORLD_PRESENTATION {
        cues.extend(wire::decode_presentation_batch(delta.payload).map_err(debug)?);
    }
    Ok(())
}

async fn failed_commit(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payload: &[u8],
) -> TestResult {
    // A deferred trigger lets the owner stage the full cast and fails at SQL COMMIT.
    // The sequence survives the rollback and proves the trigger ran.
    sqlx::raw_sql(
        "CREATE SEQUENCE add0023_failed_commit;
         CREATE FUNCTION add0023_refuse_commit() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
         BEGIN
             PERFORM nextval('add0023_failed_commit');
             RAISE EXCEPTION 'ADD-0023 fixture refused commit' USING ERRCODE = '23514';
         END; $$;
         CREATE CONSTRAINT TRIGGER add0023_commit_failure
         AFTER INSERT ON game_character_pvp_harm
         DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION add0023_refuse_commit();",
    )
    .execute(&h.pool)
    .await?;
    let (server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async {
        let mut server = server;
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await
    };
    let drive = async {
        snapshot(&mut client).await?;
        send(
            &mut client,
            admitted.continuity.next_command_id,
            actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            payload,
        )
        .await?;
        let mut cues = Vec::new();
        loop {
            match read(&mut client).await {
                Ok(frame) => {
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    assert_ne!(envelope.message_type(), MessageType::CommandResult);
                    if envelope.message_type() == MessageType::StateDelta {
                        collect_cues(envelope.payload(), &mut cues)?;
                    }
                }
                Err(error)
                    if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|error| error.kind() == std::io::ErrorKind::UnexpectedEof) =>
                {
                    break;
                }
                Err(error) => return Err(error),
            }
        }
        assert!(cues.is_empty(), "rolled-back cast published {cues:?}");
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, outcome) =
        tokio::time::timeout(Duration::from_secs(40), join_two(serve, drive)).await?;
    outcome?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    let attempted: bool = sqlx::query_scalar("SELECT is_called FROM add0023_failed_commit")
        .fetch_one(&h.pool)
        .await?;
    assert!(attempted, "cast must reach the deferred commit trigger");
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(count, 0);
    Ok(())
}
