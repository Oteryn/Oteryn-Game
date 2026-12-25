use super::cyclopedia_fixtures::support::exchange;
use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::{Dependencies, TestResult, reset};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{WorldId, decode_wire_envelope};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    character_info::CharacterInfoReply,
    connection::{
        ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
        IDLE_LIVENESS, serve_admitted,
    },
    item_fence_of,
    tcp_tls::{read_frame, write_frame},
};
use oteryn_protocol_oteryn::character_info::{
    CAPABILITY_CHARACTER_INFO_V1, COMMAND_TYPE_CHARACTER_INFO, CharacterInfoOperation,
    CharacterTitle,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, encode_client_command,
};
use std::time::Duration;

#[test]
fn lost_select_reply_replays_once_after_reconnect_and_stale_titles_stay_revoked() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                reset();
                let h = Harness::create_with_admission_seed(admin, "p12a_reconnect", true, false).await?;
                prepare_owned_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let recovery = RecoverySource::start(&h).await?;
                let world = WorldId::decode(&id(42)).map_err(debug)?;
                let (controller, pin) = production_generation_with_pin(world, "content-1")?;
                let active = controller.active().ok_or("active content")?;
                let room = pin.qualified_room().clone();
                let frame = pin.frame_binding().digest();
                let deps = Dependencies::with_content(
                    pin.into_channel_pin(), room, crate::spell::cast::v1_spell_book().map_err(debug)?,
                )?;
                deps.runtime.lock().await.initialize_first_entry_position(deps.actor)?;
                let mut owner = deps.owner(&h, &authority);
                owner.evidence = &recovery.evidence;
                owner.active_generation = Some(active);
                deps.initialize(&owner).await;
                let mut admitted = deps.admitted;
                let session = admitted.game_session_id;
                let current = FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(session).await?.0;
                deps.runtime.lock().await.bind_attacker_lease(
                    deps.actor, session, current.current_character_lease(),
                ).map_err(debug)?;
                let fence = item_fence_of(current).ok_or("current item fence")?;
                admitted.item_fence = Some(fence);
                admitted.first_entry = FirstEntryOutcome::Positioned;
                let supported = [CAPABILITY_CHARACTER_INFO_V1];
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &supported)
                        .ok_or("character info capability")?;
                sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
                sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice())
                    .bind(active.identity().server_artifact_digest().as_slice())
                    .bind(active.identity().client_artifact_digest().as_slice())
                    .bind(frame.as_slice()).execute(&h.pool).await?;

                let chosen = CharacterTitle::AdeptArmorer;
                let conditional = CharacterTitle::Globetrotter;
                for title in [chosen, conditional] {
                    assert!(h.root.unlock_character_title(&authority, &h.node, fence, title, 0, None)
                        .await.map_err(debug)?);
                }
                let command_id = admitted.continuity.next_command_id;
                let payload = [3, chosen.id()];
                let request = encode_client_command(admitted.continuity.connection_generation,
                    &ClientCommandValue { command_id, command_type: COMMAND_TYPE_CHARACTER_INFO, payload: &payload },
                ).map_err(debug)?;
                let (mut server, mut client) = tokio::io::duplex(1 << 20);
                let serving = async {
                    let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
                    drop(server);
                    end
                };
                let disconnect = async {
                    loop {
                        let frame = read_frame(&mut client).await?;
                        if decode_wire_envelope(&frame).map_err(debug)?.message_type() == MessageType::SnapshotCommit {
                            break;
                        }
                    }
                    write_frame(&mut client, &request).await?;
                    // Drop the reader before receiving any select response.
                    drop(client);
                    Ok::<(), Box<dyn std::error::Error>>(())
                };
                let (end, disconnected) = tokio::time::timeout(Duration::from_secs(30),
                    super::fixture::join_two(serving, disconnect)).await?;
                disconnected?;
                let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
                    return Err(format!("select connection ended with {end:?}").into());
                };
                assert_eq!(selection(&h).await?, (Some(1), 1), "select committed before the lost reply");
                assert_eq!(owner.lose_control(lost, Duration::ZERO, None).await, ControlLossResult::Recorded);
                let token = RecoverySource::token(92)?;
                let mut resumed = resume_same_session(&owner, session, &token, 92, &supported).await?;
                assert_eq!(resumed.continuity.connection_generation, lost.continuity.connection_generation + 1);

                let mut expected_reply = vec![3];
                expected_reply.extend_from_slice(&1_u64.to_le_bytes());
                assert_eq!(exchange(&owner, &mut resumed, command_id, COMMAND_TYPE_CHARACTER_INFO, &payload).await?,
                    (CommandStatus::DuplicateReplay, expected_reply));
                let command = resumed.continuity.next_command_id;
                let (status, body) = exchange(&owner, &mut resumed, command, COMMAND_TYPE_CHARACTER_INFO, &[0, 0, 0, 1]).await?;
                assert_eq!(status, CommandStatus::Accepted);
                let count = usize::from(*body.get(69).ok_or("earned title count")?);
                let earned = body.get(70..70 + count).ok_or("earned title list")?;
                assert!(earned.contains(&chosen.id()));
                assert!(!earned.contains(&conditional.id()));
                assert_eq!(body.get(70 + count), Some(&chosen.id()));
                assert_eq!(selection(&h).await?, (Some(1), 1));

                for operation in [
                    CharacterInfoOperation::Select(None),
                    CharacterInfoOperation::Select(Some(chosen)),
                    CharacterInfoOperation::Select(Some(conditional)),
                    CharacterInfoOperation::Unlock(conditional),
                ] {
                    assert_eq!(owner.character_info_command(lost, operation).await, CharacterInfoReply::Rejected);
                }
                assert_eq!(selection(&h).await?, (Some(1), 1));
                let revoked_rows: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_titles WHERE character_id=encode($1,'hex')::uuid AND title=$2")
                    .bind(id(41).as_slice()).bind(i16::from(conditional.id())).fetch_one(&h.pool).await?;
                assert_eq!(revoked_rows, 0);

                drop(owner);
                drop(recovery);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
                eprintln!("POSTGRES_CASE_COMPLETED lost_select_reply_replays_once_after_reconnect_and_stale_titles_stay_revoked");
                Ok(())
            }).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "title reconnect thread panicked")?
        .map_err(Into::into)
}

async fn selection(h: &Harness) -> TestResult<(Option<i16>, i64)> {
    Ok(sqlx::query_as("SELECT title, revision FROM game_character_title_selection WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}
