use super::boss_activity_fixtures::exchange_command_capture;
use super::boss_encounter_fixtures::{exchange_kind, maintain_ready};
use super::fixture::{Harness, debug, id};
use super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use super::{Dependencies, TestResult, reset};
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::foundation::runtime_actor_spell_types::{
    OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
};
use crate::foundation::{
    CommandId, CommandRef, MessageType, MovementLocalPosition, RuntimeScopeRefV1,
    decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink, record_batch_kills};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, IDLE_LIVENESS, serve_admitted},
    guild_intent::GuildReply,
    tcp_tls::{read_frame, write_frame},
};
use oteryn_client_ui::boss_encounter::{
    BossEncounterPanel, Intent, apply_result, panel_text, request,
};
use oteryn_gameplay_encounters::bosses::hazard_primal::primal_menace_think as rules;
use oteryn_protocol_oteryn::activity_scope::ActivityScope;
use oteryn_protocol_oteryn::boss_encounter as wire;
use oteryn_protocol_oteryn::hazard::COMMAND_TYPE_HAZARD;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command_for_session,
};

#[path = "client_e2e/w10.rs"]
mod client_e2e;

#[test]
fn f_w10_primal_client_lever_selection_and_return_match_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, false, false).await
    })
}

#[test]
fn f_w10_primal_lost_lever_ack_recovers_the_same_run_and_fences_stale_selection() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        scenario(admin, true, false).await
    })
}

async fn scenario(admin: String, lose_ack: bool, client: bool) -> TestResult {
    reset();
    let (scene, activation_pin) = SourceScene::new_with_activation(
        PinnedActivitySourceRoom::Primal,
        MovementLocalPosition {
            x: 33548,
            y: 32752,
            floor: 14,
        },
    )?;
    let native = scene
        .controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("Source rune Content")?;
    let deps = Dependencies::with_content(
        scene.pin.clone(),
        scene.room.clone(),
        native.spell_book().clone(),
    )?;
    let h = Harness::create_with_admission_seed(admin, "f_w10_primal_flow", false, false).await?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
    super::house_transfer_fixtures::prepare_owned_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.evidence = &evidence.evidence;
    install_scene(&mut owner, &scene, PinnedActivitySourceRoom::Primal)?;
    let map_revision = crate::map::overlay::map_revision(
        owner
            .bundle_map()
            .ok_or("source bundle map")?
            .overlay
            .base(),
    );
    super::boss_activity_fixtures::issue_content_and_reset_with_runtime_pin(
        &h,
        &activation_pin,
        &scene.pin,
        &map_revision,
    )
    .await?;
    let mut admitted = deps.admitted;
    let (offered, scope, generation) = {
        let runtime = owner.runtime.lock().await;
        let offers=crate::gameplay_transport::world_required_capabilities::with_native_map_presentation_offer(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,owner.active_generation,
            Some(&scene.room),runtime.content_pin());
        (
            offers,
            runtime.binding().runtime_scope(),
            runtime.binding().scope_generation().get(),
        )
    };
    owner.required_capabilities=crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
        &[11,18,30],scope,generation,"policy-1",offered).map_err(debug)?;
    let supported = [
        4,
        6,
        7,
        10,
        11,
        15,
        18,
        23,
        30,
        92,
        wire::CAPABILITY_BOSS_ENCOUNTER_V1,
        385,
        oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_NATIVE_OBJECT_APPEARANCE_V1,
    ];
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::connection::fresh_capability_selection(&owner, &supported)
            .await
            .ok_or("actual source-qualified native boss/cue negotiation")?;
    prepare_player(&h, &owner, &mut admitted, 1999).await?;
    super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
    if client {
        let result = client_e2e::exercise(&h, &owner, admitted).await;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        return result;
    }
    let instance = super::activity_runtime_fixtures::allocate_ready_instance(&h, 209).await?;
    super::srx3_primal_prewarm::assert_empty_ready_instance(&h, &mut owner, instance).await?;

    let durable_levels = || async {
        sqlx::query_as::<_, (i16, i16)>(
            "SELECT unlocked, selected FROM game_character_hazard WHERE character_id=encode($1,'hex')::uuid",
        ).bind(id(41).as_slice()).fetch_one(&h.pool).await
    };
    assert_eq!(durable_levels().await?, (1, 1));
    let origin = admitted;
    let boss_key = "oteryn:creature.the_primal_menace";
    let mut panel = BossEncounterPanel {
        selected: true,
        ..Default::default()
    };
    panel.fields[0] = boss_key.into();
    if lose_ack {
        lose_lever_ack(&h, &owner, origin, boss_key).await?;
        let stale = owner.activity_runtimes.current_connection(origin);
        assert_ne!(stale.game_session_id, origin.game_session_id);
        // The prewarm fixture moves the owner clock forward. Advance that
        // clock through the native CreatureCheck reservation before resuming.
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(4))
            .ok_or("combat owner clock")?;
        let running = owner
            .resolve_runtime_view(stale)
            .await
            .map_err(|_| "resolve committed unacknowledged Instance")?
            .ok_or("live Instance")?;
        super::srx3_primal_fixtures::drain_actual_native_through(
            &running,
            running.owner_now().get(),
            true,
        )
        .await?;
        assert!(
            running
                .states
                .spell_states
                .lock()
                .await
                .primal_callbacks
                .source_started_for_test()
        );
        let boss_before = live_boss(&running).await?;
        let token = super::house_transfer_fixtures::RecoverySource::token(221)?;
        admitted = super::house_transfer_fixtures::resume_same_session(
            &owner,
            origin.game_session_id,
            &token,
            221,
            &supported,
        )
        .await?;
        assert_eq!(admitted.game_session_id, stale.game_session_id);
        assert_eq!(admitted.runtime_actor, stale.runtime_actor);
        assert_eq!(
            admitted.continuity.connection_generation,
            stale.continuity.connection_generation + 1
        );
        assert_eq!(live_boss(&running).await?, boss_before);
        assert!(matches!(
            running
                .hazard_wire(
                    stale,
                    stale.continuity.next_command_id,
                    COMMAND_TYPE_HAZARD,
                    &[1]
                )
                .await,
            GuildReply::Rejected
        ));
        let selections: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_character_hazard_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(selections, 0);
    } else {
        let command = request(&mut panel, Intent::Enter).ok_or("native lever intent")?;
        assert_eq!(command.kind, wire::COMMAND_TYPE_BOSS_LEVER);
        let key = wire::decode_boss_key(&command.payload)
            .map_err(debug)?
            .boss_key;
        assert_eq!(key, boss_key);
        let mut capture = Vec::new();
        let (id, entry, barrier) = exchange_command_capture(
            &owner,
            &mut admitted,
            &key,
            true,
            command.kind,
            &mut capture,
        )
        .await?;
        assert!(apply_result(&mut panel, &recorded_reply(&capture, id)?));
        assert!(panel.summary.starts_with("Boss entry accepted. Deadline: "));
        let wire::BossActivityReply::Accepted {
            handoff,
            deadline_unix_ms: Some(_),
        } = entry
        else {
            return Err(format!("entry receipt: {entry:?}").into());
        };
        let entry_scope = barrier.ok_or("entry scope")?;
        assert_eq!(entry_scope.handoff, handoff);
        assert_eq!(
            entry_scope.source_session,
            *origin.game_session_id.as_bytes()
        );
        assert_eq!(entry_scope.session, *admitted.game_session_id.as_bytes());
        let RuntimeScopeRefV1::Instance {
            world_id,
            instance_id,
        } = instance
        else {
            return Err("allocated Primal Instance".into());
        };
        assert_eq!(
            entry_scope.scope,
            ActivityScope::Instance {
                world: *world_id.as_bytes(),
                instance: instance_id,
            }
        );
    }
    assert_eq!(
        admitted.item_fence.ok_or("Instance fence")?.runtime_scope,
        instance
    );

    let destination = owner
        .resolve_runtime_view(admitted)
        .await
        .map_err(|_| "resolve active Primal Instance")?
        .ok_or("active Primal Instance")?;
    let actor = admitted.runtime_actor.ok_or("live participant")?;
    let now = destination.owner_now();
    let boss_policy = native
        .policies()
        .policies()
        .iter()
        .find(|row| row.definition_key == rules::PRIMAL_MENACE_KEY)
        .ok_or("source boss policy")?;
    {
        let mut runtime = destination.runtime.lock().await;
        let target = runtime
            .positioned_melee_census()
            .map_err(debug)?
            .into_iter()
            .find(|(target, _, _)| {
                runtime
                    .companion_snapshot(*target)
                    .is_ok_and(|row| row.state.policy.definition_key == rules::PRIMAL_MENACE_KEY)
            })
            .map(|row| row.0)
            .ok_or("living source boss")?;
        let current = admitted.item_fence.ok_or("Instance fence")?;
        let batch = OwnerCombatBatch {
            caster: actor,
            attacker: crate::foundation::CharacterId::decode(current.character_id.as_bytes())
                .map_err(debug)?,
            current_lease_generation: current.character_lease_generation,
            command: CommandRef::new(admitted.game_session_id, CommandId::new(91).map_err(debug)?),
            occurrence: SpellOccurrenceBinding {
                id: "f-w10-primal-lethal".into(),
                revisions: ["r1", "r1", "r1", "r1", "r1"].map(str::to_owned),
            },
            binding: b"f-w10-primal-lethal".to_vec(),
            anchor: None,
            now_us: Some(now),
            now_ms: now.get() / 1000,
            effects: vec![OwnerCombatEffect {
                target,
                sub_ordinal: 0,
                change: OwnerCombatChange::Damage {
                    target_atom: runtime.creature_spell_target_atom(target).map_err(debug)?,
                    magnitude: boss_policy.maximum_health,
                },
            }],
            deferred: None,
        };
        let staged = runtime.stage_spell_batch(&batch).map_err(debug)?;
        let receipt = runtime.commit_spell_batch(staged).map_err(debug)?;
        assert!(receipt.applied);
        assert!(receipt.effects.iter().any(|effect| {
            effect.target == target
                && effect
                    .health
                    .is_some_and(|health| health.health_before > 0 && health.health_after == 0)
        }));
        let attack = destination.states.attack.try_lock().map_err(debug)?;
        record_batch_kills(
            &mut runtime,
            KillSink {
                prey: None,
                activity: &[],
                queue: attack.kills(),
                rewards: native.reward_table(),
                charms: None,
            },
            &receipt,
            now.get() / 1000,
        );
        assert!(runtime.retains_corpse_projection(target));
    }
    assert_eq!(
        destination
            .drain_kill_rewards(admitted.game_session_id)
            .await,
        DrainOutcome::Drained
    );

    assert_eq!(durable_levels().await?, (2, 1));
    let selection = admitted.continuity.next_command_id;
    panel.fields[2] = "2".into();
    let command = request(&mut panel, Intent::HazardSelect).ok_or("native Hazard intent")?;
    assert_eq!(command.kind, COMMAND_TYPE_HAZARD);
    assert_eq!(command.payload, [2]);
    let mut capture = Vec::new();
    maintain_ready(&owner).await?;
    let (status, payload, scope, sent) = super::guild_wire_fixtures::exchange_capture(
        &owner,
        &mut admitted,
        selection,
        command.kind,
        |_| Ok(command.payload),
        false,
        &mut capture,
    )
    .await?;
    assert_eq!(sent, [2]);
    assert_eq!(
        (status, payload, scope),
        (CommandStatus::Accepted, vec![2, 2], None)
    );
    assert!(apply_result(
        &mut panel,
        &recorded_reply(&capture, selection)?
    ));
    assert_eq!(panel.hazard, Some((2, 2)));
    assert_eq!(panel.fields[2], "2");
    assert_eq!(panel.summary, "Hazard: 2 | Unlocked: 2");
    assert!(panel_text(&panel).contains("hazard 2"));
    assert_eq!(
        exchange_kind(&owner, &mut admitted, selection, COMMAND_TYPE_HAZARD, &[2]).await?,
        (CommandStatus::DuplicateReplay, vec![2, 2]),
    );
    assert_eq!(durable_levels().await?, (2, 2));
    assert_eq!(
        destination
            .runtime
            .lock()
            .await
            .hazard_level(actor, admitted.game_session_id),
        Some(2),
    );
    let deadline: i64 =
        sqlx::query_scalar("SELECT exit_deadline FROM game_boss_room_activities WHERE state=2")
            .fetch_one(&h.pool)
            .await?;
    h.root
        .set_test_quest_clock(deadline.div_euclid(1_000) + 1)
        .map_err(debug)?;
    let private_session = admitted.game_session_id;
    let command = request(&mut panel, Intent::Defeated).ok_or("native return intent")?;
    assert_eq!(command.kind, wire::COMMAND_TYPE_BOSS_DEFEATED);
    let key = wire::decode_boss_key(&command.payload)
        .map_err(debug)?
        .boss_key;
    assert_eq!(key, boss_key);
    let mut capture = Vec::new();
    let (id, reply, returned) = exchange_command_capture(
        &owner,
        &mut admitted,
        &key,
        true,
        command.kind,
        &mut capture,
    )
    .await?;
    assert!(apply_result(&mut panel, &recorded_reply(&capture, id)?));
    assert_eq!(panel.summary, "Boss return accepted");
    let wire::BossActivityReply::Accepted { handoff, .. } = reply else {
        return Err(format!("return receipt: {reply:?}").into());
    };
    let returned = returned.ok_or("return scope")?;
    assert_eq!(returned.handoff, handoff);
    assert_eq!(returned.source_session, *private_session.as_bytes());
    assert_eq!(returned.session, *admitted.game_session_id.as_bytes());
    let origin_scope = origin.item_fence.ok_or("source fence")?.runtime_scope;
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = origin_scope
    else {
        return Err("expected origin Channel".into());
    };
    assert_eq!(
        returned.scope,
        ActivityScope::Channel {
            world: *world_id.as_bytes(),
            channel: *channel_id.as_bytes(),
        }
    );
    assert_eq!(
        admitted.item_fence.ok_or("return fence")?.runtime_scope,
        origin_scope
    );

    let query = request(&mut panel, Intent::HazardQuery).ok_or("returned Hazard query")?;
    assert_eq!(query.kind, COMMAND_TYPE_HAZARD);
    assert!(query.payload.is_empty());
    let command = admitted.continuity.next_command_id;
    let mut frames = Vec::new();
    maintain_ready(&owner).await?;
    let (status, payload, scope, sent) = super::guild_wire_fixtures::exchange_capture(
        &owner,
        &mut admitted,
        command,
        query.kind,
        |_| Ok(query.payload),
        false,
        &mut frames,
    )
    .await?;
    assert_eq!(
        (status, payload, scope),
        (CommandStatus::Accepted, vec![2, 2], None)
    );
    assert!(sent.is_empty());
    assert!(apply_result(&mut panel, &recorded_reply(&frames, command)?));
    assert!(panel_text(&panel).contains("Selected level 2 of 2 unlocked"));
    let counts: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_activity_runtime_entries),
                (SELECT count(*) FROM game_activity_runtime_returns),
                (SELECT count(*) FROM game_character_primal_hazard_receipts),
                (SELECT count(*) FROM game_character_hazard_receipts WHERE selected_requested=2),
                (SELECT count(*) FROM game_character_boss_cooldowns)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(counts, (1, 1, 1, 1, 1));
    drop(destination);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    if lose_ack {
        println!(
            "POSTGRES_CASE_COMPLETED f_w10_primal_lost_lever_ack_recovers_the_same_run_and_fences_stale_selection"
        );
    } else {
        println!(
            "POSTGRES_CASE_COMPLETED f_w10_primal_client_lever_selection_and_return_match_postgres"
        );
    }
    Ok(())
}

async fn live_boss(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<crate::foundation::ExactActorRef> {
    let runtime = owner.runtime.lock().await;
    runtime
        .visible_entities()
        .creatures
        .into_iter()
        .find(|creature| {
            runtime
                .matches_live_creature_identity(creature.actor, rules::PRIMAL_MENACE_KEY.as_bytes())
        })
        .map(|creature| creature.actor)
        .ok_or_else(|| "same living boss during reconnect".into())
}

async fn lose_lever_ack(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    origin: AdmittedSession,
    key: &str,
) -> TestResult {
    let (server, mut client) = tokio::io::duplex(16_384);
    let mut server = super::wire_ready_fixtures::ready_input(server, owner.root);
    let serving = async move { serve_admitted(&mut server, origin, owner, IDLE_LIVENESS).await };
    let driving = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        write_frame(
            &mut client,
            &encode_client_command_for_session(
                origin.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: origin.continuity.next_command_id,
                    command_type: wire::COMMAND_TYPE_BOSS_LEVER,
                    payload: &wire::encode_boss_key(key).map_err(debug)?,
                },
                origin.game_session_id.as_bytes(),
            )
            .map_err(debug)?,
        )
        .await?;
        loop {
            let entries: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_activity_runtime_entries")
                    .fetch_one(&h.pool)
                    .await?;
            if entries == 1 {
                // Discard the stream after commit without receiving any lever reply.
                drop(client);
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
            assert_eq!(entries, 0);
        }
    };
    tokio::pin!(serving);
    tokio::select! {
        biased;
        result = driving => result?,
        end = &mut serving => return Err(format!("lever connection ended before durable entry: {end:?}").into()),
    }
    serving.await;
    Ok(())
}

fn recorded_reply(frames: &[Vec<u8>], id: u64) -> TestResult<oteryn_session::GatedCommandResult> {
    for frame in frames {
        let envelope = decode_wire_envelope(frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, id);
            return Ok(oteryn_session::GatedCommandResult {
                command_id: reply.command_id,
                server_sequence: envelope.server_sequence(),
                status: reply.status,
                payload: reply.payload.to_vec(),
            });
        }
    }
    Err("no recorded command reply".into())
}
