//! S16a: reach the placed Oressa, confirm a vocation over the wire and relog.
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id};
use super::full_world_support::relogin_request;
use super::item_look_fixtures::read_frame;
use super::kill_reward_e2e_fixtures::scenario_thread::{LARGE_STACK_BYTES, run_async_with_stack};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceCommitOutcome, ExperienceRewardOccurrence,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, GameSessionId, GameSessionState, MovementFacing, NpcPlacement,
    NpcPlacementTable, NpcPlacements, WorldId,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::gameplay_transport::vocation_choice::DAWNPORT_CHOICE_NPC;
use crate::gameplay_transport::{AdmissionRetryBudget, ComposedFreshAdmission};
use crate::map::overlay::TilePos;
use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
use oteryn_dev_client::client_ui::cyclopedia_character::{
    self, CyclopediaCharacterPanel, Intent, TabExtensions,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::world_spatial_entities::{self as entities, EntityKind, EntityRef};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, cyclopedia_character as stats,
    decode_command_result, decode_snapshot_chunk, decode_state_delta, decode_wire_envelope,
    encode_client_command, logout, npc_service as npc, world_spatial as spatial,
};
use std::io::Write as _;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

const LEVEL: u32 = 8;

#[test]
fn oressa_confirmed_choice_relog_postgres() -> TestResult {
    // The debug journey with the client runtime overflows the default 64 MiB stack.
    run_async_with_stack(LARGE_STACK_BYTES, async |admin| {
        let h = Harness::create_with_admission_seed(admin, "s16a_oressa", false, false).await?;
        eprintln!("PG_EXECUTED S16a oressa_confirmed_choice_relog_postgres");
        let result = journey(&h).await;
        let cleanup = h.cleanup().await;
        let recordings = result?;
        cleanup?;
        if let Some(dir) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
            let path = std::path::Path::new(&dir).join("s16a-wire.bin");
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?;
            file.write_all(&recordings)?;
            file.sync_all()?;
            println!(
                "SEAM_EVIDENCE e2e_capture scenario=S16a.client status=CAPTURED evidence=s16a-wire.bin"
            );
        }
        Ok(())
    })
}

async fn journey(h: &Harness) -> TestResult<Vec<u8>> {
    let request = prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &pin).await?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let mut families = oteryn_world_bundle_compiler::project::Families::default();
    families.add_npc_placements(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00500-00999.json"
    )))?;
    let placement = families
        .npc_placements
        .iter()
        .find(|entry| entry.npc == DAWNPORT_CHOICE_NPC)
        .ok_or("authored Oressa placement")?;
    let (x, y, floor) = placement.cell;
    let floor = -i8::try_from(floor)?;
    // Start on the clear tiles at the west side of Oressa's room. Keep the
    // source terrain and NPC position so STEP crosses an actual room tile.
    let start = TilePos {
        x: x - 2,
        y: y - 2,
        floor,
    };
    let map = super::source_world_crop::world(start, TilePos { x, y, floor }, start, native)?;
    let cells = map
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        pin.qualified_room(),
        &map,
        world,
        &cells,
    )?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content(channel_pin, room, native.spell_book().clone())?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner
        .states
        .chat
        .install_npc_talk(Arc::new(NpcTalkBook::default()));
    {
        let mut runtime = deps.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        runtime
            .place_npcs(
                &NpcPlacementTable {
                    npcs: vec![NpcPlacements {
                        key: DAWNPORT_CHOICE_NPC.into(),
                        placements: vec![NpcPlacement {
                            x,
                            y,
                            floor,
                            direction: MovementFacing::North,
                        }],
                    }],
                },
                |key| key == DAWNPORT_CHOICE_NPC,
                true,
            )
            .map_err(debug)?;
    }

    let first = deps.admitted.game_session_id;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    // Level is an allowed fixture. Award the threshold through the progression owner before
    // entry so the original actor loads the real level and vocation from PostgreSQL.
    let mut initial = deps.admitted;
    owner.admit_progression_session(&mut initial).await;
    let progression = owner
        .progression_binding(first)
        .ok_or("initial progression binding")?;
    let xp = progression
        .policy
        .thresholds
        .iter()
        .find(|row| row.level == LEVEL)
        .ok_or("level eight threshold")?
        .minimum_experience;
    let fence = current_fence(&owner, first).await?;
    let award = h
        .root
        .commit_character_experience(
            &authority,
            &h.node,
            fence,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                amount: xp,
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
        )
        .await
        .map_err(debug)?;
    assert!(
        matches!(award, ExperienceCommitOutcome::Committed(_)),
        "{award:?}"
    );
    let xp = u64::try_from(xp.get())?;

    let mut admitted = enter(&owner, first, deps.actor, &request).await?;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            npc::CAPABILITY_NPC_SERVICE_V1,
            entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            logout::CAPABILITY_LOGOUT_V1,
            stats::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            stats::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
        ],
    )
    .ok_or("Oressa wire capabilities")?;

    let mut recordings = serve_until_logout(&owner, admitted, async |client| {
        let view = spatial_snapshot(client).await?;
        let oressa = view
            .entities
            .iter()
            .find(|entry| {
                entry.kind == EntityKind::Npc
                    && entry.position.x == i32::from(x)
                    && entry.position.y == i32::from(y)
                    && entry.position.floor == view.actor_position.floor
            })
            .ok_or("Oressa in initial client interest")?;
        assert_eq!(
            (view.actor_position.x, view.actor_position.y),
            (i32::from(start.x), i32::from(start.y))
        );
        assert_stats(client, 1, xp, "none").await?;
        let step = command(
            client,
            2,
            spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            &spatial::encode_step_intent(spatial::StepDirection::South),
        )
        .await?;
        assert_eq!(step.status, CommandStatus::Accepted);
        assert_eq!(
            spatial::decode_step_result(&step.payload).map_err(debug)?,
            spatial::StepDisposition::Moved
        );
        talk(
            client,
            3,
            oressa.entity,
            "hi",
            "Welcome. Ask about a vocation when you are ready to choose.",
        )
        .await?;
        talk(
            client,
            4,
            oressa.entity,
            "knight",
            "Do you wish to become a knight? Say yes to confirm, or no to reconsider.",
        )
        .await?;
        assert_stats(client, 5, xp, "none").await?;
        talk(
            client,
            6,
            oressa.entity,
            "yes",
            "Your vocation is now knight.",
        )
        .await?;
        assert_stats(client, 7, xp, "knight").await?;
        send_logout(client, 8).await
    })
    .await?;

    assert_eq!(
        store.current_session(first).await?.session_state(),
        GameSessionState::Terminal
    );
    let (second, request) = relogin_request(h).await?;
    assert_ne!(second, first);
    let actor = {
        let mut runtime = deps.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(second).map_err(debug)?;
        runtime.commit_fresh_session(reservation).map_err(debug)?
    };
    assert_ne!(actor, deps.actor);
    let mut fresh = enter(&owner, second, actor, &request).await?;
    fresh.continuity.selected_capabilities = admitted.continuity.selected_capabilities;

    let relog = serve_until_logout(&owner, fresh, async |client| {
        let view = spatial_snapshot(client).await?;
        assert_eq!(
            (
                view.actor_position.x,
                view.actor_position.y,
                view.actor_position.floor
            ),
            (
                i32::from(start.x),
                i32::from(start.y + 1),
                -i16::from(start.floor)
            ),
            "relog restores the approach tile",
        );
        let oressa = view
            .entities
            .iter()
            .find(|entry| {
                entry.kind == EntityKind::Npc
                    && entry.position.x == i32::from(x)
                    && entry.position.y == i32::from(y)
                    && entry.position.floor == view.actor_position.floor
            })
            .ok_or("Oressa in relog client interest")?;
        assert_stats(client, 1, xp, "knight").await?;
        talk(
            client,
            2,
            oressa.entity,
            "hi",
            "Welcome. Ask about a vocation when you are ready to choose.",
        )
        .await?;
        talk(
            client,
            3,
            oressa.entity,
            "druid",
            "Do you wish to become a druid? Say yes to confirm, or no to reconsider.",
        )
        .await?;
        talk(
            client,
            4,
            oressa.entity,
            "yes",
            "Reach level 8 before making your first vocation choice.",
        )
        .await?;
        assert_stats(client, 5, xp, "knight").await?;
        send_logout(client, 6).await
    })
    .await?;

    let build = h
        .root
        .read_character_build_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(build.vocation(), "knight");
    let receipts: Vec<(String, String, i64, i64, i64, i64)> = sqlx::query_as(
        "SELECT vocation_before,vocation_after,level_before,level_after,experience_before,experience_after
         FROM game_character_build_receipts WHERE character_id=encode($1,'hex')::uuid AND cause='vocation_choice' LIMIT 2",
    ).bind(fence.character_id.as_bytes().as_slice()).fetch_all(&h.pool).await?;
    let level = i64::from(LEVEL);
    let xp = i64::try_from(xp)?;
    assert_eq!(
        receipts,
        [("none".into(), "knight".into(), level, level, xp, xp)]
    );
    recordings.extend(relog);
    Ok(recordings)
}

async fn enter(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    actor: crate::foundation::ExactActorRef,
    request: &crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1,
) -> TestResult<AdmittedSession> {
    use crate::gameplay_transport::connection::{ControllerBinding, SessionContinuity};
    let current = FreshAdmissionStore::from_root(owner.root.clone())
        .current_session(session)
        .await?;
    let transport = current.current_transport().ok_or("active controller")?;
    let budget = AdmissionRetryBudget::for_root(&session, owner.root);
    let (entry, item_fence, position) =
        Box::pin(owner.enter_committed_actor(&budget, request, session, transport, actor)).await;
    assert_eq!(entry, FirstEntryOutcome::Positioned);
    let fence = current_fence(owner, session).await?;
    assert!(owner.track_restored(
        session,
        actor,
        &position.ok_or("admission position")?,
        fence
    ));
    let mut admitted = AdmittedSession {
        game_session_id: session,
        world_id: owner.world_id,
        channel_id: owner.channel_id,
        runtime_actor: Some(actor),
        first_entry: entry,
        controller: Some(ControllerBinding {
            transport,
            account_id: crate::gameplay_transport::store::uuid_bytes(&request.binding().account_id)
                .ok_or("admitted account identity")?,
        }),
        continuity: SessionContinuity::FRESH,
        item_fence: Some(item_fence.ok_or("admission item fence")?),
    };
    owner.admit_loop_training(&mut admitted).await;
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    Ok(admitted)
}

async fn serve_until_logout(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    journey: impl AsyncFnOnce(&mut RecordingClient) -> TestResult,
) -> TestResult<Vec<u8>> {
    let (mut server, stream) = tokio::io::duplex(1 << 16);
    let mut client = RecordingClient {
        stream,
        frames: Vec::new(),
    };
    let serve = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
            "{end:?}"
        );
        Ok(())
    };
    tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serve, journey(&mut client))
    })
    .await
    .map_err(|_| "Oressa wire journey timed out")??;
    // Use the real admitted identifiers and preserve every received post-admission frame.
    // The session replay supplies only the fixture handshake, never gameplay payloads.
    let mut transcript = Vec::new();
    transcript.extend(admitted.game_session_id.as_bytes());
    transcript.extend(admitted.world_id.as_bytes());
    transcript.extend(admitted.channel_id.as_bytes());
    transcript.extend(u32::try_from(client.frames.len())?.to_be_bytes());
    transcript.extend(client.frames);
    Ok(transcript)
}

struct RecordingClient {
    stream: DuplexStream,
    frames: Vec<u8>,
}

impl RecordingClient {
    async fn receive(&mut self) -> TestResult<Vec<u8>> {
        let frame = read_frame(&mut self.stream).await?;
        self.frames
            .extend(u32::try_from(frame.len())?.to_be_bytes());
        self.frames.extend_from_slice(&frame);
        Ok(frame)
    }
}

async fn spatial_snapshot(
    client: &mut RecordingClient,
) -> TestResult<entities::WorldSpatialEntitiesSnapshot> {
    loop {
        let frame = client.receive().await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotChunk {
            let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
            for domain in domains {
                if domain.domain_id == spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
                    return entities::decode_world_spatial_entities_snapshot(domain.payload)
                        .map_err(debug);
                }
            }
        }
        assert_ne!(
            envelope.message_type(),
            MessageType::SnapshotCommit,
            "missing spatial snapshot"
        );
    }
}

async fn command(
    client: &mut RecordingClient,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<GatedCommandResult> {
    let frame = encode_client_command(
        1,
        &ClientCommandValue {
            command_id: id,
            command_type: kind,
            payload,
        },
    )
    .map_err(debug)?;
    client.stream.write_u32(u32::try_from(frame.len())?).await?;
    client.stream.write_all(&frame).await?;
    loop {
        let frame = client.receive().await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_ne!(
            envelope.message_type(),
            MessageType::ProtocolError,
            "command {id}/{kind}"
        );
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            return Ok(GatedCommandResult {
                command_id: result.command_id,
                status: result.status,
                server_sequence: envelope.server_sequence(),
                payload: result.payload.to_vec(),
            });
        }
    }
}

async fn talk(
    client: &mut RecordingClient,
    id: u64,
    oressa: EntityRef,
    text: &str,
    expected: &str,
) -> TestResult {
    let intent = npc::encode_npc_talk_intent(&npc::NpcTalkIntent {
        npc_actor: oressa,
        text: text.into(),
    })
    .map_err(debug)?;
    let reply = command(client, id, npc::COMMAND_TYPE_NPC_TALK_INTENT, &intent).await?;
    let disposition = npc::decode_npc_intent_result(&reply.payload).map_err(debug)?;
    let offered = expected != "Reach level 8 before making your first vocation choice.";
    let (status, expected_disposition) = if offered {
        (CommandStatus::Accepted, npc::NpcIntentDisposition::Ok)
    } else {
        (CommandStatus::Rejected, npc::NpcIntentDisposition::Rejected)
    };
    assert_eq!(disposition, expected_disposition, "Oressa {text}");
    assert_eq!(reply.status, status, "Oressa {text}");
    loop {
        let frame = client.receive().await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id == npc::STATE_DOMAIN_NPC_CONVERSATION
                && envelope.server_sequence() > reply.server_sequence
            {
                let conversation = npc::decode_npc_conversation(delta.payload).map_err(debug)?;
                assert_eq!(conversation.open.map(|(actor, _)| actor), Some(oressa));
                assert_eq!(
                    conversation.lines,
                    [expected],
                    "Oressa {text}: {disposition:?}"
                );
                return Ok(());
            }
        }
    }
}

async fn assert_stats(
    client: &mut RecordingClient,
    id: u64,
    xp: u64,
    vocation: &str,
) -> TestResult {
    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        extensions: TabExtensions {
            vocation: true,
            death_details: false,
        },
        ..Default::default()
    };
    let query =
        cyclopedia_character::request(&mut panel, Intent::Tab).ok_or("GeneralStats request")?;
    let reply = command(client, id, query.kind, &query.payload).await?;
    assert_eq!(reply.status, CommandStatus::Accepted, "GeneralStats query");
    assert!(
        cyclopedia_character::apply_result(&mut panel, &reply),
        "invalid GeneralStats reply"
    );
    let general = panel.general.ok_or("projected GeneralStats")?;
    assert_eq!((general.experience, general.level), (xp, LEVEL));
    let expected = stats::vocation_id(vocation).ok_or("canonical vocation ID")?;
    assert_eq!(panel.own_vocation_id, Some(expected));
    Ok(())
}

async fn send_logout(client: &mut RecordingClient, id: u64) -> TestResult {
    let reply = command(client, id, logout::COMMAND_TYPE_LOGOUT_INTENT, &[]).await?;
    assert_eq!(
        logout::decode_logout_result(&reply.payload).map_err(debug)?,
        logout::LogoutResult::Accepted
    );
    assert_eq!(reply.status, CommandStatus::Accepted);
    Ok(())
}
