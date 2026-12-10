//! Wire and durable-state coverage for the Newhaven tutorial's return hole.
use super::fixture::{Harness, debug, id, run};
use super::tutorial_vitals_fixture::{admit, native_asset_revisions, publish_native_activation};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::WorldId;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{ConnectionEnd, FirstEntryOutcome};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_gameplay_quests::tutorial::{ISLET_TEMPLE, TutorialStep};
use oteryn_protocol_oteryn::tutorial_notices::{
    CAPABILITY_TUTORIAL_NOTICES_V1, STATE_DOMAIN_TUTORIAL_NOTICES, TutorialNotice,
    decode_tutorial_notice,
};
use oteryn_protocol_oteryn::world_spatial::{self, StepDirection, StepDisposition};
use oteryn_protocol_oteryn::{ClientCommandValue, CommandStatus, MessageType};
use tokio::io::AsyncWriteExt;

#[test]
fn newhaven_hole_step_is_blocked_before_the_status_hint_without_progress() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("tutorial-hole", || {
        run(async |admin| {
            let h = Harness::create_newhaven(admin, "tutorial_hole").await?;
            let request = prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            publish_native_activation(&h, &pin).await?;
            let active = controller.active().ok_or("active generation")?;
            native_asset_revisions(&h, active).await?;
            let room = pin.qualified_room().clone();
            let channel_pin = ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                room.map_revision_digest(),
                ISLET_TEMPLE,
            );
            let deps = Dependencies::with_content(
                channel_pin,
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            let mut admitted = deps.admitted;
            Box::pin(owner.admit_progression_session(&mut admitted)).await;
            admit(&owner, &deps, &request).await?;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let session = admitted.game_session_id;
            owner.states.command_ingress.admit(session);
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(debug)?
                .ok_or("gameplay fence")?;
            admitted.item_fence = Some(fence.item_fence());
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                &[OfferedCapability {
                    id: CAPABILITY_TUTORIAL_NOTICES_V1,
                    requires: &[],
                }],
                &[CAPABILITY_TUTORIAL_NOTICES_V1],
            )
            .ok_or("tutorial notices capability")?;
            let before = owner
                .tutorial_progress(fence)
                .await
                .map_err(debug)?
                .ok_or("tutorial progress")?;
            assert_eq!(before.progress.step, TutorialStep::Islet);
            let position = deps
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            assert_eq!((position.x, position.y, position.floor), ISLET_TEMPLE);

            // Crystal 201189f8 data-global/scripts/quests/newhaven/movement_init_newhaven.lua:9-16.
            let command_id = admitted.continuity.next_command_id;
            let frame = oteryn_protocol_oteryn::encode_client_command_for_session(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                    payload: &world_spatial::encode_step_intent(StepDirection::West),
                },
                session.as_bytes(),
            )
            .map_err(debug)?;
            let (mut server, mut client) = tokio::io::duplex(1 << 21);
            write_frame(&mut client, &frame).await?;
            let serve = async {
                let end = super::quest_world_callbacks_fixtures::boxed_quest_connection(
                    &mut server,
                    admitted,
                    &owner,
                )
                .await;
                drop(server);
                assert!(
                    matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                    "{end:?}"
                );
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            let receive = async {
                let mut result_seen = false;
                let mut notices = Vec::new();
                loop {
                    let frame = match read_frame(&mut client).await {
                        Ok(frame) => frame,
                        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                        Err(error) => return Err(error.into()),
                    };
                    if std::env::var_os("OTERYN_ADD0031_CAPTURE").is_some() {
                        println!("ADD0031_WIRE_FRAME {frame:?}");
                    }
                    let envelope =
                        oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?;
                    match envelope.message_type() {
                        MessageType::CommandResult => {
                            let result =
                                oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                                    .map_err(debug)?;
                            assert!(!result_seen, "duplicate STEP result");
                            assert_eq!(result.command_id, command_id);
                            assert_eq!(result.status, CommandStatus::Accepted);
                            assert_eq!(
                                world_spatial::decode_step_result(result.payload).map_err(debug)?,
                                StepDisposition::Blocked
                            );
                            result_seen = true;
                        }
                        MessageType::StateDelta => {
                            let delta =
                                oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                                    .map_err(debug)?;
                            if delta.domain_id == STATE_DOMAIN_TUTORIAL_NOTICES {
                                assert!(result_seen, "tutorial hint preceded the STEP result");
                                assert_eq!((delta.base_revision, delta.new_revision), (0, 1));
                                notices.push(decode_tutorial_notice(delta.payload).map_err(debug)?);
                                client.shutdown().await?;
                            }
                        }
                        MessageType::ProtocolError => {
                            return Err("STEP produced a protocol error".into());
                        }
                        _ => {}
                    }
                }
                Ok::<_, Box<dyn std::error::Error>>((result_seen, notices))
            };
            let ((), (result_seen, notices)) =
                tokio::time::timeout(std::time::Duration::from_secs(10), async {
                    tokio::try_join!(serve, receive)
                })
                .await??;
            assert!(result_seen);
            assert_eq!(
                notices,
                [TutorialNotice::StatusText(
                    "I should not climb down again but rather venture forth.".into()
                )]
            );
            let after_position = deps
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            assert_eq!(after_position, position);
            let after = owner
                .tutorial_progress(fence)
                .await
                .map_err(debug)?
                .ok_or("tutorial progress after STEP")?;
            assert_eq!(after, before);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            println!(
                "POSTGRES_CASE_COMPLETED newhaven_hole_step_is_blocked_before_the_status_hint_without_progress"
            );
            Ok(())
        })
    })
}
