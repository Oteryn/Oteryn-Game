#[path = "client_e2e/w20b.rs"]
mod client_e2e;

use super::autowalk_fixtures::read;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, join_two, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::item_look_fixtures::seed_main_backpack;
use super::source_boss_handoff_fixtures::with_step_peer;
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ChannelContentPin, CharacterId, CharacterLease, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, ResumeAttempt, serve_admitted,
};
use crate::gameplay_transport::{
    AdmissionRetryBudget, ComposedFreshAdmission, item_fence_of, native_cue_offer,
    tcp_tls,
};
use crate::spell::cast::CharacterCastFacts;
use oteryn_dev_client::client_runtime::spell::{SpellFeedback, cast_selected};
use oteryn_protocol_oteryn::{self as wire, CommandStatus, actor_spell, presentation};
use oteryn_session::SessionEvent;
use std::{num::NonZeroU32, time::Duration};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn f_uispellbar_native_casts_publish_exact_sparse_timers_and_commit_conjure_cost() -> TestResult {
    run_case(
        "f_uispellbar_native_casts_publish_exact_sparse_timers_and_commit_conjure_cost",
        Case::Bar,
    )
}

#[test]
fn f_uispellbar_unacknowledged_conjure_replays_once_after_resume_and_fences_old_commands()
-> TestResult {
    run_case(
        "f_uispellbar_unacknowledged_conjure_replays_once_after_resume_and_fences_old_commands",
        Case::LostAck,
    )
}

#[derive(Clone, Copy)]
enum Case {
    Bar,
    LostAck,
    ClientLight,
}

fn run_case(name: &str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| scenario(admin, case).await).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "spell bar PostgreSQL thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(admin: String, case: Case) -> TestResult {
    let lose_ack = matches!(case, Case::LostAck);
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room();
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, -7),
    );
    let book = native.spell_book();
    let deps = Dependencies::with_content(channel_pin, room.clone(), book.clone())?;
    let h = Harness::create_with_admission_seed(admin, "f_uispellbar_cast", false, false).await?;
    let recovery = if lose_ack {
        let recovery = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        Some(recovery)
    } else {
        prepare_current_session(&h).await?;
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.active_generation = Some(active);
    owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(Some(room), Some(room));
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let actor = deps.actor;
    owner.admit_progression_session(&mut admitted).await;
    let progression = owner
        .progression_binding(session)
        .ok_or("paladin progression")?;
    let level = 20;
    let experience = progression
        .policy
        .thresholds
        .iter()
        .find(|threshold| threshold.level == level)
        .ok_or("paladin level threshold")?
        .minimum_experience;
    let formula = native.training_formula().ok_or("training formula")?;
    let build =
        convert_vocation(formula, &DurableBuildState::default(), "paladin").map_err(debug)?;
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
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(
                &runtime,
                actor,
                session,
                CharacterCastFacts {
                    vocation: crate::spell::Vocation::Paladin,
                    level,
                    max_mana: 2000,
                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                },
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("caster")?;
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        state
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
        state.restore_saved_vitals(100, 50);
    }
    seed_main_backpack(&h, &[]).await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    assert!(
        AdmissionRetryBudget::for_root(&session, &h.root)
            .retry_until(async || owner.ensure_source_map_initialized().await)
            .await
    );
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?
        .0;
    admitted.item_fence = item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let offer = native_cue_offer::offered(owner.offered_capabilities(), true);
    let selected = &[
        4,
        6,
        7,
        presentation::CAPABILITY_PRESENTATION_V1,
        presentation::CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1,
    ];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offer, selected).ok_or("cooldown selection")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        selected
    );
    let index = |words| -> TestResult<NonZeroU32> {
        let key = &book.spoken(words).ok_or("spoken spell")?.spell.key;
        (1..=u32::try_from(book.source_len())?)
            .filter_map(NonZeroU32::new)
            .find(|index| {
                book.source_indexed(*index)
                    .is_some_and(|(spell, enabled)| enabled && &spell.key == key)
            })
            .ok_or_else(|| "cast index missing".into())
    };
    let arrow = index("exevo infir con")?;
    let light = index("exura")?;
    let clock = NativeOwnerClock::new(&owner);
    clock.set(1_000_000);
    if matches!(case, Case::ClientLight) {
        client_e2e::exercise(&h, &owner, admitted, index("utevo lux")?).await?;
        drop(clock);
        drop(owner);
        drop(authority);
        drop(seal);
        return h.cleanup().await;
    }
    let (mana_before, soul_before) = if lose_ack {
        lose_cast_ack_and_replay(&owner, admitted, arrow).await?
    } else {
        let unknown =
            NonZeroU32::new(u32::try_from(book.source_len())? + 1).ok_or("unknown index")?;
        let spear = index("exori infir con")?;
        casts_with_client(&owner, admitted, [arrow, light, unknown, spear], &clock).await?
    };
    let costs: Vec<(String, String)> = sqlx::query_as(
        "SELECT spell_production_key, convert_from(cost, 'UTF8') FROM game_spell_item_receipts ORDER BY command_id",
    ).fetch_all(&h.pool).await?;
    let observed = costs
        .into_iter()
        .map(|(key, cost)| {
            serde_json::from_str::<serde_json::Value>(&cost).map(|cost| {
                (
                    key,
                    [
                        cost["mana_before"].clone(),
                        cost["mana_after"].clone(),
                        cost["soul_before"].clone(),
                        cost["soul_after"].clone(),
                    ],
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut expected = vec![(
        "candidate:spell/arrow_call".to_owned(),
        [mana_before, mana_before - 30, soul_before, soul_before - 1].map(serde_json::Value::from),
    )];
    if !lose_ack {
        expected.push((
            "candidate:spell/light_healing".to_owned(),
            [
                mana_before - 30,
                mana_before - 50,
                soul_before - 1,
                soul_before - 1,
            ]
            .map(serde_json::Value::from),
        ));
    }
    assert_eq!(observed, expected);
    let arrows: i64 = sqlx::query_scalar("SELECT COALESCE(sum(quantity), 0)::bigint FROM game_item_instances WHERE definition_production_key = 'oteryn:item.tibia.i21470' AND lifecycle = 1")
        .fetch_one(&h.pool).await?;
    assert_eq!(arrows, 30);
    drop(clock);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn casts_with_client(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    [arrow, light, unknown, spear]: [NonZeroU32; 4],
    clock: &NativeOwnerClock<'_>,
) -> TestResult<(u32, u32)> {
    with_step_peer(owner, admitted, async |mut client| {
        let initial = *client.actor_vitals().ok_or("initial vitals")?;
        assert!(
            client
                .actor_cooldown_snapshot()
                .ok_or("initial cooldowns")?
                .entries
                .is_empty()
        );
        assert_eq!(initial.mana, 50);
        let mut feedback = SpellFeedback::default();
        for (index, aimed, status, disposition, message) in [
            (
                unknown,
                false,
                CommandStatus::Rejected,
                actor_spell::SpellCastDisposition::Rejected,
                "Spells unavailable",
            ),
            (
                spear,
                true,
                CommandStatus::Accepted,
                actor_spell::SpellCastDisposition::TargetRequired,
                "Select a target first",
            ),
        ] {
            let refused = cast_selected(&mut client, &mut feedback, index, aimed).await?;
            assert_eq!(refused.status, status);
            assert_eq!(refused.disposition, disposition);
            assert_eq!(feedback.text(), Some(message));
            assert!(refused.actor_vitals_delta.is_none());
            assert_eq!(client.actor_vitals(), Some(&initial));
            assert!(client.take_events().iter().all(|event| !matches!(
                event,
                SessionEvent::ActorCooldowns(_) | SessionEvent::ActorVitals(_)
            )));
        }
        let mut before = initial;
        let mut bar = oteryn_client_ui::spell_action_bar::ActionBarPanel::default();
        let first_slot = NonZeroU32::MIN;
        let last_slot = first_slot.saturating_add(11);
        assert!(bar.bar.bind(11, Some(arrow)));
        assert!(bar.bar.bind(0, Some(light)));
        // Independent references for resource costs and simultaneous spell/group cooldowns.
        // https://tibia.fandom.com/wiki/Arrow_Call
        // https://tibia.fandom.com/wiki/Light_Healing
        for (slot, spell, mana, soul, group_id, duration) in [
            (last_slot, arrow, 30, 1, 3, 2000),
            (first_slot, light, 20, 0, 2, 1000),
        ] {
            let binding = bar.bar.spell(slot).ok_or("native slot binding")?;
            assert_eq!(binding, spell);
            let outcome = cast_selected(&mut client, &mut feedback, binding, false).await?;
            assert_eq!(feedback.text(), Some("Spell cast"));
            assert_eq!(outcome.status, CommandStatus::Accepted);
            assert_eq!(outcome.disposition, actor_spell::SpellCastDisposition::Cast);
            let vitals = outcome.actor_vitals_delta.ok_or("cast vitals")?;
            assert_eq!(
                (vitals.value.mana, vitals.value.soul),
                (before.mana - mana, before.soul - soul)
            );
            let timers: Vec<_> = client
                .take_events()
                .into_iter()
                .filter_map(|event| match event {
                    SessionEvent::ActorCooldowns(delta) => Some(delta),
                    _ => None,
                })
                .collect();
            assert_eq!(timers.len(), 1);
            assert!(timers[0].server_sequence < outcome.result_server_sequence);
            assert!(outcome.result_server_sequence < vitals.server_sequence);
            assert!(!timers[0].value.snapshot);
            assert_eq!(timers[0].value.server_now_ms, 0);
            assert_eq!(
                timers[0].value.entries,
                [
                    presentation::ActorCooldown {
                        kind: presentation::ActorCooldownKind::Spell,
                        id: spell.get(),
                        expires_at_ms: duration
                    },
                    presentation::ActorCooldown {
                        kind: presentation::ActorCooldownKind::Group,
                        id: group_id,
                        expires_at_ms: duration
                    },
                ]
            );
            let update = &timers[0].value;
            bar.apply_cooldowns(update);
            assert_eq!(
                bar.remaining_ms_at(spell, &[group_id], update.received_at),
                duration
            );
            before = vitals.value;
        }
        clock.set(3_000_000);
        let refused = cast_selected(&mut client, &mut feedback, arrow, false).await?;
        assert_eq!(feedback.text(), Some("Not enough mana"));
        assert_eq!(refused.status, CommandStatus::Accepted);
        assert_eq!(
            refused.disposition,
            actor_spell::SpellCastDisposition::NotEnoughMana
        );
        assert!(refused.actor_vitals_delta.is_none());
        assert_eq!(client.actor_vitals(), Some(&before));
        assert!(client.take_events().iter().all(|event| !matches!(
            event,
            SessionEvent::ActorCooldowns(_) | SessionEvent::ActorVitals(_)
        )));
        let actor = admitted.runtime_actor.ok_or("caster")?;
        let live = owner
            .observe_vitals(actor, admitted.game_session_id)
            .await
            .ok_or("live vitals after refusals")?;
        assert_eq!(live.1, before);
        Ok((initial.mana, initial.soul))
    })
    .await
}

async fn lose_cast_ack_and_replay(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
) -> TestResult<(u32, u32)> {
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let session = admitted.game_session_id;
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("before cast")?
        .1;
    let command_id = admitted.continuity.next_command_id;
    let payload = actor_spell::encode_spell_cast_intent(&actor_spell::SpellCastIntent {
        spell,
        target: actor_spell::SpellTarget::None,
        aim_at_target: false,
    });
    let send = async |socket: &mut DuplexStream, generation, command_id| -> TestResult {
        let request = wire::encode_client_command(
            generation,
            &wire::ClientCommandValue {
                command_id,
                command_type: actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        tcp_tls::write_frame(socket, &request).await?;
        Ok(())
    };
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let driving = async {
        let (_, snapshot) = read_join(&mut client).await?;
        assert!(snapshot.entries.is_empty());
        send(&mut client, 1, command_id).await?;
        let last_applied = loop {
            let bytes = read(&mut client).await?;
            let frame = wire::decode_wire_envelope(&bytes).map_err(debug)?;
            assert_ne!(frame.message_type(), wire::MessageType::CommandResult);
            if frame.message_type() == wire::MessageType::StateDelta {
                let delta = wire::decode_state_delta(frame.payload()).map_err(debug)?;
                if delta.domain_id == presentation::STATE_DOMAIN_ACTOR_COOLDOWNS {
                    assert_eq!(
                        delta.delta_type,
                        presentation::DELTA_TYPE_ACTOR_COOLDOWNS_SPARSE_V1
                    );
                    break frame.server_sequence();
                }
            }
        };
        // The committed cooldown was delivered, but the native caller never read the result.
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(last_applied)
    };
    let (end, last_applied) =
        tokio::time::timeout(Duration::from_secs(35), join_two(serving, driving)).await?;
    let last_applied = last_applied?;
    let ConnectionEnd::AdmittedThenDisconnected(retained) = end else {
        return Err(format!("cast connection ended: {end:?}").into());
    };
    assert_eq!(retained.continuity.next_command_id, command_id + 1);
    assert!(retained.continuity.server_sequence > last_applied);
    let paid = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("paid vitals")?;
    assert_eq!(
        (paid.1.mana, paid.1.soul),
        (before.mana - 30, before.soul - 1)
    );
    assert_eq!(
        owner.lose_control(retained, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(93)?;
    let resumed = owner
        .resume(ResumeAttempt {
            game_session_id: session,
            recovery_material: token.as_bytes(),
            transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[93; 16])
                .map_err(debug)?,
            last_applied_server_sequence: last_applied,
            supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })
        .await
        .map_err(debug)?;
    assert_eq!(resumed.continuity.connection_generation, 2);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS);
    let driving = async {
        let (joined, timers) = read_join(&mut client).await?;
        assert_eq!(joined, paid.1);
        assert_eq!(timers.server_now_ms, 1000);
        assert_eq!(
            timers.entries,
            [
                presentation::ActorCooldown {
                    kind: presentation::ActorCooldownKind::Spell,
                    id: spell.get(),
                    expires_at_ms: 3000
                },
                presentation::ActorCooldown {
                    kind: presentation::ActorCooldownKind::Group,
                    id: 3,
                    expires_at_ms: 3000
                },
            ]
        );
        send(&mut client, 2, command_id).await?;
        loop {
            let bytes = read(&mut client).await?;
            let frame = wire::decode_wire_envelope(&bytes).map_err(debug)?;
            match frame.message_type() {
                wire::MessageType::CommandResult => {
                    let reply = wire::decode_command_result(frame.payload()).map_err(debug)?;
                    assert_eq!(reply.command_id, command_id);
                    assert_eq!(reply.status, CommandStatus::DuplicateReplay);
                    assert_eq!(
                        actor_spell::decode_spell_cast_result(reply.payload).map_err(debug)?,
                        actor_spell::SpellCastDisposition::Cast
                    );
                    break;
                }
                wire::MessageType::StateDelta => {
                    let delta = wire::decode_state_delta(frame.payload()).map_err(debug)?;
                    assert_ne!(delta.domain_id, presentation::STATE_DOMAIN_ACTOR_COOLDOWNS);
                    assert_ne!(delta.domain_id, actor_spell::STATE_DOMAIN_ACTOR_VITALS);
                }
                _ => {}
            }
        }

        send(&mut client, 1, command_id + 1).await?;
        let bytes = read(&mut client).await?;
        let frame = wire::decode_wire_envelope(&bytes).map_err(debug)?;
        assert_eq!(frame.message_type(), wire::MessageType::ProtocolError);
        let error = wire::decode_protocol_error(frame.payload()).map_err(debug)?;
        assert_eq!(
            error.error_code,
            wire::FoundationProtocolError::StaleConnectionGeneration.code()
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) =
        tokio::time::timeout(Duration::from_secs(35), join_two(serving, driving)).await?;
    result?;
    assert_eq!(owner.observe_vitals(actor, session).await, Some(paid));
    Ok((before.mana, before.soul))
}

async fn read_join(
    client: &mut DuplexStream,
) -> TestResult<(actor_spell::ActorVitals, presentation::ActorCooldowns)> {
    let mut vitals = None;
    let mut timers = None;
    loop {
        let bytes = read(client).await?;
        let frame = wire::decode_wire_envelope(&bytes).map_err(debug)?;
        match frame.message_type() {
            wire::MessageType::SnapshotChunk => {
                let (_, rows) = wire::decode_snapshot_chunk(frame.payload()).map_err(debug)?;
                for row in rows {
                    match row.domain_id {
                        actor_spell::STATE_DOMAIN_ACTOR_VITALS => {
                            vitals =
                                Some(actor_spell::decode_actor_vitals(row.payload).map_err(debug)?)
                        }
                        presentation::STATE_DOMAIN_ACTOR_COOLDOWNS => {
                            timers = Some(
                                presentation::decode_actor_cooldowns(row.payload).map_err(debug)?,
                            )
                        }
                        _ => {}
                    }
                }
            }
            wire::MessageType::SnapshotCommit => {
                return Ok((
                    vitals.ok_or("joined vitals")?,
                    timers.ok_or("joined cooldowns")?,
                ));
            }
            _ => {}
        }
    }
}
