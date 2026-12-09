use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, run};
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelContentPin, CharacterLease, FoundationProtocolError,
    MessageType, WorldId, decode_wire_envelope,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::actor_spell::tests::FACTS;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::write_frame;
use oteryn_gameplay_entities::{ActorConditionTransition, ConditionOwnerError, ConditionSource};
use oteryn_gameplay_foundation::foundation::condition::{ApplicationFacts, ConditionSourceKind};
use oteryn_protocol_oteryn::actor_spell::{
    SpellCastDisposition as Disposition, SpellCastIntent, SpellTarget,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityLight;
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
use std::io;
use std::num::NonZeroU32;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncWrite, DuplexStream};

#[derive(Clone, Copy)]
enum Check {
    Refusal(&'static str, Disposition),
    StalePredecessor,
    Overlap,
    LostReply,
    StaleGeneration,
}

#[test]
fn f_w20b_underlevel_light_cast_refuses_without_changing_vitals_or_light() -> TestResult {
    scenario(
        "f_w20b_underlevel_light_cast_refuses_without_changing_vitals_or_light",
        7,
        90,
        Check::Refusal("Light", Disposition::LevelTooLow),
    )
}

#[test]
fn f_w20b_free_ultimate_light_cast_refuses_without_changing_vitals_or_light() -> TestResult {
    scenario(
        "f_w20b_free_ultimate_light_cast_refuses_without_changing_vitals_or_light",
        26,
        200,
        Check::Refusal("Ultimate Light", Disposition::Rejected),
    )
}

#[test]
fn f_w20b_light_cast_without_mana_refuses_without_changing_vitals_or_light() -> TestResult {
    scenario(
        "f_w20b_light_cast_without_mana_refuses_without_changing_vitals_or_light",
        8,
        19,
        Check::Refusal("Light", Disposition::NotEnoughMana),
    )
}

#[test]
fn f_w20b_stale_active_light_predecessor_cannot_publish_or_mutate_vitals() -> TestResult {
    scenario(
        "f_w20b_stale_active_light_predecessor_cannot_publish_or_mutate_vitals",
        13,
        200,
        Check::StalePredecessor,
    )
}

#[test]
fn f_w20b_overlapping_lights_project_the_strongest_and_fall_back_at_expiry() -> TestResult {
    scenario(
        "f_w20b_overlapping_lights_project_the_strongest_and_fall_back_at_expiry",
        13,
        200,
        Check::Overlap,
    )
}

#[test]
fn f_w20b_resuming_after_losing_cast_reply_replays_one_debit_and_original_expiry() -> TestResult {
    scenario(
        "f_w20b_resuming_after_losing_cast_reply_replays_one_debit_and_original_expiry",
        13,
        200,
        Check::LostReply,
    )
}

#[test]
fn f_w20b_superseded_transport_generation_cannot_cast_or_publish_light() -> TestResult {
    scenario(
        "f_w20b_superseded_transport_generation_cannot_cast_or_publish_light",
        13,
        200,
        Check::StaleGeneration,
    )
}

fn scenario(name: &'static str, level: u32, max_mana: u32, check: Check) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "w20b_light", false, false).await?;
                let result = exercise(&h, level, max_mana, check).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup?;
                println!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "light PostgreSQL thread panicked")??;
    Ok(())
}

async fn exercise(h: &Harness, level: u32, max_mana: u32, check: Check) -> TestResult {
    let recovery = if matches!(check, Check::LostReply | Check::StaleGeneration) {
        let recovery = super::house_transfer_fixtures::RecoverySource::start(h).await?;
        super::house_transfer_fixtures::prepare_owned_session(h).await?;
        Some(recovery)
    } else {
        prepare_current_session(h).await?;
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )
    .map_err(debug)?;
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native content")?;
    let room = pin.qualified_room().clone();
    let content_pin = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (12, 14, -7),
    );
    let mut deps =
        Dependencies::with_content(content_pin, room.clone(), native.spell_book().clone())?;
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let actor = deps.actor;
    owner.admit_progression_session(&mut admitted).await;
    let progression = owner.progression_binding(session).ok_or("progression")?;
    let experience = progression
        .policy
        .thresholds
        .iter()
        .find(|threshold| threshold.level == level)
        .ok_or("caster level threshold")?
        .minimum_experience;
    let formula = native.training_formula().ok_or("training formula")?;
    let initial = DurableBuildState::default();
    let druid = convert_vocation(formula, &initial, "druid").map_err(debug)?;
    let fence = current_fence(&owner, session).await?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            fence,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: initial,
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
                occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                amount: experience,
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    let clock = NativeOwnerClock::new(&owner);
    clock.set(1_000);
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
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(
                &runtime,
                actor,
                session,
                crate::spell::cast::CharacterCastFacts {
                    level,
                    max_mana,
                    ..FACTS
                },
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("caster state")?;
        assert!(states.load_owned_build(&runtime, actor, session, &druid));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&druid, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice())
        .bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice())
        .execute(&h.pool).await?;
    h.root
        .initialize_familiar_group(&authority, &h.node, current_fence(&owner, session).await?)
        .await
        .map_err(debug)?;
    h.root.await_ready().await?;
    match check {
        Check::Refusal(spell, expected) => {
            check_refusal(&owner, &deps, spell, max_mana, expected).await
        }
        Check::StalePredecessor => check_stale_predecessor(&owner, &deps).await,
        Check::Overlap => check_overlap(&owner, &deps).await,
        Check::LostReply | Check::StaleGeneration => {
            admitted.item_fence = Some(fence.item_fence());
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let caps = &[6, 19];
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), caps)
                    .ok_or("light capabilities")?;
            assert_eq!(admitted.continuity.selected_capabilities.as_slice(), caps);
            owner.states.command_ingress.admit(session);
            check_resume(&owner, &deps, admitted, matches!(check, Check::LostReply)).await
        }
    }
}

fn spell_intent(book: &crate::spell::SpellBook, spell: &str) -> TestResult<SpellCastIntent> {
    let index = (1..=book.source_len())
        .filter_map(|index| u32::try_from(index).ok().and_then(NonZeroU32::new))
        .find(|&index| book.indexed(index).is_some_and(|entry| entry.name == spell))
        .ok_or("source spell index")?;
    Ok(SpellCastIntent {
        spell: index,
        target: SpellTarget::None,
        aim_at_target: false,
    })
}

async fn check_refusal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    spell: &str,
    max_mana: u32,
    expected: Disposition,
) -> TestResult {
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("caster vitals")?;
    assert_eq!(before.1.mana, max_mana);
    let before_lights = owner
        .observe_channel_entities(actor)
        .await
        .ok_or("before entity view")?
        .lights;
    assert!(!before_lights.contains_key(&actor.placement_identity()));
    let outcome = owner
        .complete_actor_spell(actor, session, 1, spell_intent(&deps.spells, spell)?)
        .await
        .ok_or("cast completion")?;
    assert_eq!(outcome.disposition, expected, "{spell}");
    assert_eq!(owner.observe_vitals(actor, session).await, Some(before));
    let after_lights = owner
        .observe_channel_entities(actor)
        .await
        .ok_or("after entity view")?
        .lights;
    assert_eq!(after_lights, before_lights);
    Ok(())
}

fn light_definition(
    book: &crate::spell::SpellBook,
    spell: &str,
) -> TestResult<crate::foundation::ConditionDefinition> {
    let index = spell_intent(book, spell)?.spell;
    let source = book
        .indexed(index)
        .and_then(|spell| spell.authored.as_ref())
        .ok_or("authored light")?;
    let effect = source.dependencies.effects.first().ok_or("light effect")?;
    crate::spell::actor_conditions::condition_definition(effect, &source.dependencies)
        .map_err(|error| format!("light condition definition: {error:?}").into())
}

async fn current_light(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult<Option<EntityLight>> {
    Ok(owner
        .observe_channel_entities(deps.actor)
        .await
        .ok_or("entity view")?
        .lights
        .get(&deps.actor.placement_identity())
        .copied())
}

async fn check_stale_predecessor(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    let clock = NativeOwnerClock::new(owner);
    clock.set(1_000_000);
    let session = deps.admitted.game_session_id;
    let actor = deps.actor;
    let light = light_definition(&deps.spells, "Light")?;
    let great = light_definition(&deps.spells, "Great Light")?;
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("caster vitals")?;
    {
        let mut runtime = deps.runtime.lock().await;
        let now = owner.owner_now();
        let root = GameplayDecisionRoot::from_bytes([51; 32]);
        let transition = |definition, occurrence| ActorConditionTransition::Apply {
            definition,
            source: ConditionSource {
                actor,
                session: Some(session),
                kind: ConditionSourceKind::SelfUse,
            },
            immunities: &[],
            facts: ApplicationFacts {
                now: now.get(),
                base_speed: 220,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &root,
                occurrence: DecisionOccurrenceId::from_bytes([occurrence; 16]),
            },
        };
        let initial = runtime
            .prepare_actor_condition(actor, Some(session), transition(&light, 1), now)
            .map_err(debug)?;
        assert!(
            runtime
                .commit_actor_condition(&initial, now)
                .map_err(debug)?
        );
        let stale = runtime
            .prepare_actor_condition(actor, Some(session), transition(&light, 2), now)
            .map_err(debug)?;
        let winner = runtime
            .prepare_actor_condition(actor, Some(session), transition(&great, 3), now)
            .map_err(debug)?;
        assert!(
            runtime
                .commit_actor_condition(&winner, now)
                .map_err(debug)?
        );
        assert_eq!(
            runtime.commit_actor_condition(&stale, now),
            Err(ConditionOwnerError::StalePlan)
        );
    }
    assert_eq!(
        current_light(owner, deps).await?,
        Some(EntityLight {
            level: 8,
            color: 215
        })
    );
    assert_eq!(owner.observe_vitals(actor, session).await, Some(before));
    Ok(())
}

async fn check_overlap(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
) -> TestResult {
    let clock = NativeOwnerClock::new(owner);
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let light = light_definition(&deps.spells, "Light")?;
    let start = 1_000_000;
    clock.set(start);
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("caster vitals")?;
    let outcome = owner
        .complete_actor_spell(
            actor,
            session,
            1,
            spell_intent(&deps.spells, "Great Light")?,
        )
        .await
        .ok_or("Great Light completion")?;
    assert_eq!(outcome.disposition, Disposition::Cast);
    let paid = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("paid vitals")?;
    assert_eq!(before.1.mana.checked_sub(paid.1.mana), Some(60));

    // Crystal 201189f8 spell values: https://tibia.fandom.com/wiki/Light and
    // https://tibia.fandom.com/wiki/Great_Light. Great Light loses one level per
    // 86,875 ms and expires after 695 s. Light uses 61,666 ms steps over 370 s.
    install_native_light(owner, deps, &light, 1).await?;
    for (offset, level) in [(0, 8), (86_874_999, 8), (86_875_000, 7)] {
        clock.set(start + offset);
        assert_eq!(
            current_light(owner, deps).await?,
            Some(EntityLight { level, color: 215 }),
            "elapsed {offset} us"
        );
    }
    // Refresh the independent weaker source late in Great Light's lifetime.
    // When Great Light expires the actor still has one level from Light.
    let refresh = 340_000_000;
    clock.set(start + refresh);
    install_native_light(owner, deps, &light, 2).await?;
    for (offset, level) in [
        (refresh, 6),
        (refresh + 61_665_999, 6),
        (refresh + 61_666_000, 5),
        (694_999_999, 1),
        (695_000_000, 1),
    ] {
        clock.set(start + offset);
        assert_eq!(
            current_light(owner, deps).await?,
            Some(EntityLight { level, color: 215 }),
            "elapsed {offset} us"
        );
    }
    clock.set(start + refresh + 370_000_000);
    assert_eq!(current_light(owner, deps).await?, None);
    assert_eq!(owner.observe_vitals(actor, session).await, Some(paid));
    Ok(())
}

async fn install_native_light(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    definition: &crate::foundation::ConditionDefinition,
    occurrence: u8,
) -> TestResult {
    let session = deps.admitted.game_session_id;
    let actor = deps.actor;
    let mut runtime = deps.runtime.lock().await;
    let now = owner.owner_now();
    let root = GameplayDecisionRoot::from_bytes([51; 32]);
    let plan = runtime
        .prepare_actor_condition(
            actor,
            Some(session),
            ActorConditionTransition::Apply {
                definition,
                source: ConditionSource {
                    actor,
                    session: Some(session),
                    kind: ConditionSourceKind::SelfUse,
                },
                immunities: &[],
                facts: ApplicationFacts {
                    now: now.get(),
                    base_speed: 220,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: true,
                    decision_root: &root,
                    occurrence: DecisionOccurrenceId::from_bytes([occurrence; 16]),
                },
            },
            now,
        )
        .map_err(debug)?;
    assert!(runtime.commit_actor_condition(&plan, now).map_err(debug)?);
    Ok(())
}

async fn check_resume(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    admitted: AdmittedSession,
    lost_reply: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::actor_spell::{
        COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT as CAST, decode_spell_cast_result,
        encode_spell_cast_intent,
    };
    use oteryn_protocol_oteryn::{ClientCommandValue, CommandStatus, encode_client_command};

    let clock = NativeOwnerClock::new(owner);
    let start = 1_000_000;
    clock.set(start);
    let actor = deps.actor;
    let session = admitted.game_session_id;
    let generation = admitted.continuity.connection_generation;
    let payload = encode_spell_cast_intent(&spell_intent(&deps.spells, "Light")?);
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("caster vitals")?;
    assert_eq!(current_light(owner, deps).await?, None);

    let lost = if lost_reply {
        let frame = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: 1,
                command_type: CAST,
                payload: &payload,
            },
        )?;
        let (server, mut client) = tokio::io::duplex(1 << 20);
        let mut dropped = false;
        let end = {
            let ready = super::wire_ready_fixtures::ready_input(server, owner.root);
            let (input, output) = tokio::io::split(ready);
            let mut server = tokio::io::join(
                input,
                LoseCastReply {
                    output,
                    dropped: &mut dropped,
                },
            );
            let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
            let driving = async {
                wait_for_snapshot(&mut client).await?;
                write_frame(&mut client, &frame).await?;
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let (end, sent) = tokio::time::timeout(Duration::from_secs(30), async {
                tokio::join!(serving, driving)
            })
            .await?;
            sent?;
            end
        };
        assert!(
            dropped,
            "transport fault intercepted the accepted cast reply"
        );
        let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
            return Err(format!("first transport ended with {end:?}").into());
        };
        assert_eq!(lost.continuity.next_command_id, 2);
        let paid = owner
            .observe_vitals(actor, session)
            .await
            .ok_or("paid vitals")?;
        assert_eq!(before.1.mana.checked_sub(paid.1.mana), Some(20));
        assert_eq!(
            current_light(owner, deps).await?,
            Some(EntityLight {
                level: 6,
                color: 215
            })
        );
        lost
    } else {
        admitted
    };

    let paid = owner.observe_vitals(actor, session).await;
    owner.root.await_ready().await?;
    assert_eq!(
        owner.lose_control(lost, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    super::maintain_ready(owner.root).await?;
    let token = super::house_transfer_fixtures::RecoverySource::token(61)?;
    clock.set(start + 3_000_000);
    let mut resumed = owner
        .resume(ResumeAttempt {
            game_session_id: session,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[61; 16]).map_err(debug)?,
            last_applied_server_sequence: admitted.continuity.server_sequence,
            supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })
        .await
        .map_err(debug)?;
    assert_eq!(resumed.continuity.connection_generation, generation + 1);

    if lost_reply {
        let (results, _) = super::parameter_spell_fixtures::exchange_from(
            owner,
            &mut resumed,
            &[(CAST, payload)],
            true,
            false,
            1,
        )
        .await?;
        let [(status, reply)] = results.as_slice() else {
            return Err(format!("expected exactly one replay reply, got {results:?}").into());
        };
        assert_eq!(*status, CommandStatus::DuplicateReplay);
        assert_eq!(
            decode_spell_cast_result(reply).map_err(debug)?,
            Disposition::Cast
        );
        assert_eq!(owner.observe_vitals(actor, session).await, paid);
        // Crystal 201189f8 Light duration, https://tibia.fandom.com/wiki/Light.
        clock.set(start + 369_995_999);
        assert_eq!(
            current_light(owner, deps).await?,
            Some(EntityLight {
                level: 1,
                color: 215
            })
        );
        clock.set(start + 370_000_000);
        assert_eq!(current_light(owner, deps).await?, None);
    } else {
        let stale = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: resumed.continuity.next_command_id,
                command_type: CAST,
                payload: &payload,
            },
        )?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS);
        let driving = async {
            wait_for_snapshot(&mut client).await?;
            write_frame(&mut client, &stale).await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, sent) = tokio::time::timeout(Duration::from_secs(30), async {
            tokio::join!(serving, driving)
        })
        .await?;
        sent?;
        let ConnectionEnd::AdmittedThenClosed(
            current,
            FoundationProtocolError::StaleConnectionGeneration,
        ) = end
        else {
            return Err(format!("superseded cast ended with {end:?}").into());
        };
        assert_eq!(
            current.continuity.next_command_id,
            resumed.continuity.next_command_id
        );
        assert_eq!(owner.observe_vitals(actor, session).await, Some(before));
        assert_eq!(current_light(owner, deps).await?, None);
    }
    Ok(())
}

async fn wait_for_snapshot(client: &mut DuplexStream) -> TestResult {
    loop {
        let frame = super::item_look_fixtures::read_frame(client).await?;
        if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
            return Ok(());
        }
    }
}

struct LoseCastReply<'a, W> {
    output: W,
    dropped: &'a mut bool,
}

impl<W: AsyncWrite + Unpin> AsyncWrite for LoseCastReply<'_, W> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        use oteryn_protocol_oteryn::{CommandStatus, decode_command_result};
        if decode_wire_envelope(bytes).is_ok_and(|envelope| {
            envelope.message_type() == MessageType::CommandResult
                && decode_command_result(envelope.payload()).is_ok_and(|reply| {
                    reply.command_id == 1 && reply.status == CommandStatus::Accepted
                })
        }) {
            *self.dropped = true;
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        Pin::new(&mut self.output).poll_write(cx, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.output).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.output).poll_shutdown(cx)
    }
}
