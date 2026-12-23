use super::death_ml_loss_composed_fixtures::current_fence;
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::qualify_native_entry_room;
use crate::foundation::{CharacterId, CharacterLease, MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_content::content::spell_data::authoring::spell_from_bundle;
use oteryn_protocol_oteryn::actor_spell::{
    COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, SpellCastDisposition, SpellCastIntent, SpellTarget,
    decode_spell_cast_result, encode_spell_cast_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    ActorPosition, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
    StepDirection, StepDisposition, decode_step_result, encode_step_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
    decode_world_spatial_entities_delta,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, ServerAcceptedValue, decode_command_result,
    decode_state_delta, encode_client_command, encode_server_accepted,
};
use std::num::NonZeroU32;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

#[test]
fn stair_landing_and_aggression_refusal_reach_the_wire() -> TestResult {
    exercise(
        "stair_landing_and_aggression_refusal_reach_the_wire",
        StepDirection::East,
        ActorPosition {
            x: 2,
            y: 0,
            floor: 7,
        },
    )
}

#[test]
fn teleport_landing_and_aggression_refusal_reach_the_wire() -> TestResult {
    exercise(
        "teleport_landing_and_aggression_refusal_reach_the_wire",
        StepDirection::South,
        ActorPosition {
            x: 5,
            y: 1,
            floor: 8,
        },
    )
}

fn exercise(name: &'static str, direction: StepDirection, landing: ActorPosition) -> TestResult {
    run_async(async move |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "m03_native_frames", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let initial = Dependencies::new()?;
        let world = initial.admitted.world_id;
        let channel = initial.admitted.channel_id;
        let room = qualify_native_entry_room(world).map_err(debug)?;
        let (bytes, load) = teleport_bundle();
        let bundle = crate::map::boot::boot(&bytes, &floor_pins(load), world, channel, floor_items)
            .map_err(debug)?;
        let cells = bundle
            .movement_cells(room.movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            (0, 0, 8),
        );
        let strike = spell_from_bundle(
            &serde_json::from_str(include_str!("../../../../../../tools/content-schema/spell-authoring/samples/starter-bundles/instant-energy_strike/spell.json"))?,
            &serde_json::from_str(include_str!("../../../../../../tools/content-schema/spell-authoring/samples/starter-bundles/instant-energy_strike/dependencies.json"))?,
        ).map_err(debug)?;
        let deps = Dependencies::with_content(
            pin,
            room,
            crate::spell::SpellBook::new(vec![strike]).map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        let mut admitted = deps.admitted;
        let actor = deps.actor;
        let session = admitted.game_session_id;
        let fence = current_fence(&owner, session).await?;
        let character = CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?;
        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    actor,
                    session,
                    CharacterLease::new(character, fence.character_lease_generation)
                        .map_err(debug)?,
                )
                .map_err(debug)?;
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::gameplay_transport::actor_spell::tests::FACTS,
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("spell state")?;
        }
        let caps = [CAPABILITY_WORLD_SPATIAL_ENTITIES];
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &caps)
                .ok_or("entity capability")?;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence.item_fence());
        owner.states.command_ingress.admit(session);
        owner.states.test_owner_time.store(1, Relaxed);
        owner.states.test_step_commit_time.store(300_001, Relaxed);

        let generation = admitted.continuity.connection_generation;
        let step_id = admitted.continuity.next_command_id;
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            connection_generation: generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: step_id,
            schema_revision: 1,
            selected_capabilities: &caps,
        })
        .map_err(debug)?;
        let step = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: step_id,
                command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                payload: &encode_step_intent(direction),
            },
        )
        .map_err(debug)?;
        let cast = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: step_id + 1,
                command_type: COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                payload: &encode_spell_cast_intent(&SpellCastIntent {
                    spell: NonZeroU32::MIN,
                    target: SpellTarget::None,
                    aim_at_target: false,
                }),
            },
        )
        .map_err(debug)?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let observed = &owner;
        let read = async move {
            let mut startup = vec![accepted];
            loop {
                let frame = read_frame(&mut client).await?;
                let commit = decode_wire_envelope(&frame).map_err(debug)?.message_type()
                    == MessageType::SnapshotCommit;
                startup.push(frame);
                if commit {
                    break;
                }
            }
            write_frame(&mut client, &step).await?;
            let mut move_frames = Vec::new();
            let mut moved = false;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                let mut landed = false;
                match envelope.message_type() {
                    MessageType::CommandResult => {
                        let result = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(
                            (result.command_id, result.status),
                            (step_id, CommandStatus::Accepted)
                        );
                        assert_eq!(
                            decode_step_result(result.payload).map_err(debug)?,
                            StepDisposition::Moved
                        );
                        moved = true;
                    }
                    MessageType::StateDelta => {
                        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                        if delta.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
                            assert_eq!(delta.delta_type, DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2);
                            assert_eq!(
                                decode_world_spatial_entities_delta(delta.payload)
                                    .map_err(debug)?
                                    .actor_position,
                                landing
                            );
                            assert!(moved);
                            landed = true;
                        }
                    }
                    _ => {}
                }
                move_frames.push(frame);
                if landed {
                    break;
                }
            }
            write_frame(&mut client, &cast).await?;
            let mut cast_frames = Vec::new();
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                let done = envelope.message_type() == MessageType::CommandResult;
                if done {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(
                        (result.command_id, result.status),
                        (step_id + 1, CommandStatus::Accepted)
                    );
                    assert_eq!(
                        decode_spell_cast_result(result.payload).map_err(debug)?,
                        SpellCastDisposition::CoolingDown
                    );
                }
                cast_frames.push(frame);
                if done {
                    break;
                }
            }
            {
                // Both transitions leave the stairhop exhaust armed, whichever check refused.
                let runtime = observed.runtime.lock().await;
                let states = observed.states.spell_states.lock().await;
                assert!(
                    states
                        .get(&runtime, actor, session)
                        .ok_or("spell state")?
                        .cooldowns
                        .group_ready_at(oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY)
                        .is_some_and(|until| observed.owner_now() < until)
                );
            }
            if std::env::var_os("OTERYN_M03_RECORD_FRAMES").is_some() {
                // Retain the exact received movement and cast frames with the corresponding intents.
                let recording = serde_json::json!({
                    "character": character.as_bytes(),
                    "startup": startup, "step": step, "move_frames": move_frames,
                    "cast": cast, "cast_frames": cast_frames,
                });
                eprintln!("M03_ORIGINAL_FRAMES {name} {recording}");
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, recorded) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(
                Box::pin(serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS)),
                read
            )
        })
        .await?;
        recorded?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}
