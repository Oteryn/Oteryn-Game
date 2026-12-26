//! Drive an actual Primal entry and capture the first native wave cue on the successor scope.
use super::*;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::{
    capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
    world_required_capabilities::{BoundRequiredCapabilities, with_native_map_presentation_offer},
};
use wire::{boss_encounter as boss, native_map_cues as cues, presentation};

#[test]
fn q04_native_cue_follows_committed_primal_entry_on_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("q04-native-cue", || {
        run(async |admin| {
            super::super::reset();
            let source = PinnedActivitySourceRoom::Primal;
            let (scene, activation_pin) = SourceScene::new_with_activation(
                source,
                MovementLocalPosition {
                    x: 33548,
                    y: 32752,
                    floor: 14,
                },
            )?;
            let h =
                Harness::create_with_admission_seed(admin, "q04_native_cue", false, false).await?;
            eprintln!("Q04_NATIVE_CUE_POSTGRES_STARTED");
            let result = qualify(&h, &scene, &activation_pin, source).await;
            h.cleanup().await?;
            result?;
            eprintln!("Q04_NATIVE_CUE_POSTGRES_COMPLETED");
            Ok(())
        })
    })
}

async fn qualify(
    h: &Harness,
    scene: &SourceScene,
    activation_pin: &crate::foundation::ChannelContentPin,
    source: PinnedActivitySourceRoom,
) -> TestResult {
    let evidence = super::super::house_transfer_fixtures::RecoverySource::start(h).await?;
    super::super::house_transfer_fixtures::prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = scene.dependencies()?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &evidence.evidence;
    install_scene(&mut owner, scene, source)?;
    let map_revision = crate::map::overlay::map_revision(
        owner
            .bundle_map()
            .ok_or("Primal source bundle map")?
            .overlay
            .base(),
    );
    super::super::boss_activity_fixtures::issue_content_and_reset_with_runtime_pin(
        h,
        activation_pin,
        &scene.pin,
        &map_revision,
    )
    .await?;
    {
        let runtime = owner.owners.runtime.lock().await;
        let offers = with_native_map_presentation_offer(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            owner.active_generation,
            Some(&scene.room),
            runtime.content_pin(),
        );
        owner.owners.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
            &[11, 18, 30],
            runtime.binding().runtime_scope(),
            runtime.binding().scope_generation().get(),
            "policy-1",
            offers,
        )
        .map_err(debug)?;
    }
    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities = fresh_capability_selection(
        &owner,
        &[
            4,
            6,
            11,
            15,
            18,
            23,
            30,
            92,
            boss::CAPABILITY_BOSS_ENCOUNTER_V1,
            cues::CAPABILITY_NATIVE_MAP_CUES_V1,
        ],
    )
    .await
    .ok_or("native Primal cue negotiation")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(cues::CAPABILITY_NATIVE_MAP_CUES_V1)
    );
    prepare_player(h, &owner, &mut admitted, 1999).await?;
    super::super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    let instance = super::super::activity_runtime_fixtures::allocate_ready_instance(h, 209).await?;
    let mut frames = Vec::new();
    let origin = admitted;
    let command = boss::COMMAND_TYPE_BOSS_LEVER;
    let payload = boss::encode_boss_key("oteryn:creature.the_primal_menace").map_err(debug)?;
    let (status, reply, switch, actual) = super::super::guild_wire_fixtures::exchange_capture(
        &owner,
        &mut admitted,
        origin.continuity.next_command_id,
        command,
        |_| Ok(payload),
        true,
        &mut frames,
    )
    .await?;
    assert_eq!(status, wire::CommandStatus::Accepted);
    assert!(matches!(
        boss::decode_boss_activity_reply(&reply).map_err(debug)?,
        boss::BossActivityReply::Accepted { .. }
    ));
    let switch = switch.ok_or("native scope replacement")?;
    assert_ne!(switch.session, switch.source_session);
    let durable = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?
        .0;
    let fence = crate::gameplay_transport::item_fence_of(durable)
        .ok_or("successor durable session fence")?;
    assert_eq!(fence.runtime_scope, instance);
    assert_eq!(fence.game_session_id.as_bytes(), &switch.session);

    let shutdown = oteryn_foundation::CancellationToken::new();
    let reentry = {
        let cadence = crate::durability::DurabilityRoot::with_background_holder(
            owner.run_activity_owner_cycles(&shutdown),
        );
        tokio::select! {
            result = capture_reentry(&owner, admitted) => result?,
            () = cadence => return Err("native Primal owner cadence ended".into()),
        }
    };
    if let Some(path) = std::env::var_os("Q04_NATIVE_CUE_CAPTURE_PATH") {
        use super::super::staff_fixtures::hex;
        let registered = owner
            .activity_runtimes
            .get(instance, fence.scope_ownership_generation.get())
            .ok_or("native Primal instance")?;
        let view = owner.runtime_view(&registered);
        use crate::gameplay_transport::connection::FreshAdmissionAuthority;
        let at = view
            .observe(
                admitted
                    .runtime_actor
                    .ok_or("current native Primal player")?,
            )
            .await
            .ok_or("current native Primal position")?
            .actor_position;
        std::fs::write(
            path,
            serde_json::to_vec(&serde_json::json!({
                "schema":"OTERYN_NATIVE_SCOPE_REPLAY/v1",
                "character_id":hex(fence.character_id.as_bytes()),
                "admission":capture_metadata(origin),
                "successor":capture_metadata(admitted),
                "frames":frames.iter().map(|frame| hex(frame)).collect::<Vec<_>>(),
                "reentry":reentry.iter().map(|frame| hex(frame)).collect::<Vec<_>>(),
                "command":{"kind":command,"payload":hex(&actual)},
                "destination":[at.x,at.y,i32::from(at.floor)],
            }))?,
        )?;
    }
    Ok(())
}

async fn capture_reentry(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<Vec<Vec<u8>>> {
    let (mut client, mut server) = tokio::io::duplex(1 << 20);
    let serving = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let reading = async move {
        let generation = admitted.continuity.connection_generation;
        let mut sequence = admitted.continuity.server_sequence;
        let mut frames = Vec::new();
        loop {
            let raw = oteryn_session::read_frame(&mut client).await?;
            let frame = wire::decode_wire_envelope(&raw)?;
            sequence = sequence.max(frame.server_sequence());
            if frame.message_type() == wire::MessageType::LivenessProbe {
                let probe = wire::decode_liveness_probe(frame.payload())?;
                oteryn_session::write_frame(
                    &mut client,
                    &wire::encode_liveness_ack(generation, probe, sequence)?,
                )
                .await?;
            }
            let mut sparkle = false;
            if frame.message_type() == wire::MessageType::StateDelta {
                let delta = wire::decode_state_delta(frame.payload())?;
                if delta.domain_id == presentation::STATE_DOMAIN_WORLD_PRESENTATION
                    && delta.delta_type == cues::DELTA_TYPE_NATIVE_MAP_PRESENTATION_V1
                {
                    assert_eq!(frame.connection_generation(), generation);
                    sparkle = cues::decode_native_map_presentation_batch(delta.payload)
                        .map_err(debug)?
                        .iter()
                        .any(|event| {
                            matches!(
                                event.kind,
                                presentation::PresentationEventKind::MagicEffect {
                                    effect_id: 11,
                                    ..
                                }
                            )
                        });
                }
            }
            frames.push(raw);
            if sparkle {
                return Ok::<_, Box<dyn std::error::Error>>(frames);
            }
        }
    };
    let (result, end) = tokio::time::timeout(Duration::from_secs(35), join_two(reading, serving))
        .await
        .map_err(|_| "no native Primal wave cue after successor admission")?;
    let frames = result?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    Ok(frames)
}
