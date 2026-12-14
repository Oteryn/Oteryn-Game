#[path = "party_membership_fixtures/invite_disband.rs"]
mod invite_disband;

use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, Harness, TestResult, WORLD, debug, id,
};

use crate::foundation::{ChannelId, ChannelRuntimeV1, MessageType, WorldId, decode_wire_envelope};

use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{
        AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
        SessionContinuity, serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
};

use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;

use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command, party::*,
    world_spatial_entities::EntityRef,
};

use std::time::Duration;

use tokio::{io::AsyncWriteExt, sync::Mutex};

pub(super) fn run(partyskull: bool) -> TestResult {
    run_case(partyskull, false, ChatCase::None, None, None, None)
}

pub(super) fn run_reference_level() -> TestResult {
    run_case(false, true, ChatCase::None, None, None, None)
}

pub(super) fn run_chat() -> TestResult {
    run_case(false, false, ChatCase::Wire, None, None, None)
}

type ChatDriver = for<'h, 'a, 'b, 'c> fn(
    &'h Harness,
    &'h ComposedFreshAdmission<'a, 'b, 'c>,
    &'h mut [AdmittedSession],
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = TestResult> + 'h>,
>;

#[derive(Clone, Copy)]
enum ChatCase {
    None,
    Wire,
    #[allow(dead_code, reason = "the native client case is mounted in a separate shard")]
    Client(ChatDriver),
}

#[allow(dead_code, reason = "the native client case is mounted in a separate shard")]
pub(super) fn run_client_chat(drive: ChatDriver) -> TestResult {
    run_case(false, false, ChatCase::Client(drive), None, None, None)
}

pub(super) fn run_busy_holder() -> TestResult {
    run_case(false, false, ChatCase::None, Some(BusyCase::Existing), None, None)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BusyCase {
    Existing,
    JoinNotice,
}

pub(super) fn run_party_retry(case: BusyCase) -> TestResult {
    run_case(false, false, ChatCase::None, Some(case), None, None)
}

pub(super) fn run_notices(admin: String) -> TestResult {
    run_with_admin(admin, false, false, ChatCase::None, None, Some(NoticeCase::JoinLeave), None)
}

pub(super) fn run_invite_disband_notices(admin: String) -> TestResult {
    run_with_admin(admin, false, false, ChatCase::None, None, Some(NoticeCase::InviteDisband), None)
}

pub(super) fn run_fanout_notices(admin: String) -> TestResult {
    run_with_admin(admin, false, false, ChatCase::None, None, Some(NoticeCase::Fanout), None)
}

pub(super) fn run_leader_joined_notice(admin: String) -> TestResult {
    run_with_admin(admin, false, false, ChatCase::None, None, Some(NoticeCase::LeaderJoined), None)
}

#[derive(Clone, Copy)]
enum NoticeCase {
    Fanout,
    LeaderJoined,
    JoinLeave,
    InviteDisband,
}

#[derive(Clone, Copy)]
pub(super) enum HuntCase {
    Reset,
    ResetRecovery,
    ResetPendingRead,
    ResetLeaderExpiry,
    Valuation,
    InlineRecovery(oteryn_protocol_oteryn::analyser_party::ValuationSource),
    InlineResetRecovery,
    BusyValuation,
    BusySettingsFailure,
    BusyReset,
    NpcPrices,
}

pub(super) fn run_hunt(admin: String, case: HuntCase) -> TestResult {
    run_with_admin(admin, false, false, ChatCase::None, None, None, Some(case))
}

fn run_case(
    partyskull: bool,
    reference_level: bool,
    chat: ChatCase,
    busy: Option<BusyCase>,
    notices: Option<NoticeCase>,
    hunt: Option<HuntCase>,
) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    run_with_admin(admin, partyskull, reference_level, chat, busy, notices, hunt)
}

fn run_with_admin(
    admin: String,
    partyskull: bool,
    reference_level: bool,
    chat: ChatCase,
    busy: Option<BusyCase>,
    notices: Option<NoticeCase>,
    hunt: Option<HuntCase>,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async move {
                let h = Harness::create(
                    admin,
                    if busy.is_some() {
                        "party_busy_holder"
                    } else {
                        "party_membership_wire"
                    },
                    false,
                )
                .await
                .map_err(debug)?;
                let result = scenario(&h, partyskull, reference_level, chat, busy, notices, hunt)
                    .await
                    .map_err(|e| e.to_string());
                h.cleanup().await.map_err(debug)?;
                result
            })
        })?
        .join()
        .map_err(|_| "party wire thread panicked")??;
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum Step {
    Query,
    Invite(EntityRef),
    Accept,
    Revoke(EntityRef),
    Pass([u8; 16]),
    Kick([u8; 16]),
    Leave,
    Malformed,
    Notice(PartyMembershipChange),
}

// These fixture peers implement the same live protocol as the native client.
// Long command reads must acknowledge probes without consuming a command id.
pub(super) async fn read_live_frame(
    client: &mut tokio::io::DuplexStream,
    generation: u64,
) -> TestResult<Vec<u8>> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() != MessageType::LivenessProbe {
            return Ok(frame);
        }
        let probe =
            oteryn_protocol_oteryn::decode_liveness_probe(envelope.payload()).map_err(debug)?;
        // The fixture does not apply every streamed domain, so report no applied
        // sequence rather than claim a reducer state it has not observed.
        let ack =
            oteryn_protocol_oteryn::encode_liveness_ack(generation, probe, 0).map_err(debug)?;
        write_frame(client, &ack).await?;
    }
}

pub(super) async fn roundtrip(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    steps: &[Step],
) -> TestResult<Vec<PartyResult>> {
    let policy = if admitted.continuity.selected_capabilities.contains(CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1) {
        notice_policy()
    } else {
        IDLE_LIVENESS
    };
    roundtrip_with_policy(owner, admitted, steps, policy).await
}

pub(super) async fn roundtrip_with_policy(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    steps: &[Step],
    policy: crate::gameplay_transport::connection::LivenessPolicy,
) -> TestResult<Vec<PartyResult>> {
    let session = *admitted;
    let (mut server, mut client) = tokio::io::duplex(16_384);
    // Each peer owns its stream so an early return closes it and wakes the other peer.
    let serving = async move { serve_admitted(&mut server, session, owner, policy).await };
    let driving = async move {
        loop {
            let frame =
                read_live_frame(&mut client, session.continuity.connection_generation).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let mut results: Vec<PartyResult> = Vec::new();
        let mut notices = std::collections::VecDeque::new();
        let mut command_id = session.continuity.next_command_id;
        for step in steps {
            if let Step::Notice(change) = step {
                let notice = if let Some(notice) = notices.pop_front() { notice } else {
                    read_notice(&mut client, session.continuity.connection_generation).await?
                };
                assert_eq!(notice.change, *change);
                assert_ne!(notice.member_handle, 0);
                continue;
            }
            let intent = match step {
                Step::Revoke(target) => Some(PartyIntent::Revoke(*target)),
                Step::Invite(target) => Some(PartyIntent::Invite(*target)),
                Step::Accept => Some(PartyIntent::Accept(
                    results
                        .last()
                        .ok_or("query first")?
                        .invitations
                        .first()
                        .ok_or("invitation")?
                        .handle,
                )),
                Step::Pass(target) | Step::Kick(target) => {
                    let handle = crate::gameplay_transport::party_command::party_member_handle(
                        session, *target,
                    )
                    .ok_or("member handle")?;
                    let member = results
                        .last()
                        .ok_or("query first")?
                        .members
                        .iter()
                        .find(|member| member.handle == handle)
                        .ok_or("target missing from party query")?;
                    Some(if matches!(step, Step::Pass(_)) {
                        PartyIntent::PassLeadership(member.handle)
                    } else {
                        PartyIntent::Kick(member.handle)
                    })
                }
                Step::Leave => Some(PartyIntent::Leave),
                Step::Query | Step::Malformed | Step::Notice(_) => None,
            };
            let payload = if matches!(step, Step::Malformed) {
                vec![8, 0]
            } else if let Some(intent) = intent {
                encode_party_intent(intent).map_err(debug)?
            } else {
                Vec::new()
            };
            let command_type = if matches!(step, Step::Query) {
                COMMAND_TYPE_PARTY_QUERY
            } else {
                COMMAND_TYPE_PARTY_INTENT
            };
            let frame = encode_client_command(
                session.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            write_frame(&mut client, &frame).await?;
            loop {
                let frame =
                    read_live_frame(&mut client, session.continuity.connection_generation).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() != MessageType::CommandResult {
                    if let Some(notice) = party_notice(&envelope)? {
                        notices.push_back(notice);
                    }
                    continue;
                }
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                if matches!(step, Step::Malformed)
                    || (matches!(step, Step::Revoke(_)) && !session.continuity.selected_capabilities.contains(CAPABILITY_PARTY_REVOKE_V1))
                    || !session
                        .continuity
                        .selected_capabilities
                        .contains(CAPABILITY_PARTY_V1)
                {
                    assert_eq!(result.status, CommandStatus::Rejected);
                    assert!(result.payload.is_empty());
                } else {
                    assert_eq!(result.status, CommandStatus::Accepted);
                    results.push(decode_party_result(result.payload).map_err(debug)?);
                }
                break;
            }
            command_id += 1;
        }
        client.shutdown().await?;
        Ok(results)
    };
    let (end, result): (_, TestResult<Vec<PartyResult>>) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    match end {
        ConnectionEnd::AdmittedThenDisconnected(current) => *admitted = current,
        other => return Err(format!("party serving ended: {other:?}").into()),
    }
    result
}

fn notice_policy() -> crate::gameplay_transport::connection::LivenessPolicy {
    crate::gameplay_transport::connection::LivenessPolicy {
        interval: Duration::from_millis(500),
        missed_limit: 10,
    }
}

fn party_notice(
    envelope: &oteryn_protocol_oteryn::WireEnvelopeView<'_>,
) -> TestResult<Option<PartyMembershipNotice>> {
    if envelope.message_type() == MessageType::StateDelta {
        let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload()).map_err(debug)?;
        if delta.domain_id == oteryn_protocol_oteryn::zones_nologout::STATE_DOMAIN_SERVER_MESSAGES
            && delta.delta_type == DELTA_TYPE_PARTY_MEMBERSHIP_NOTICE_V1
        {
            return Ok(Some(decode_party_membership_notice_v2(delta.payload).map_err(debug)?));
        }
    }
    Ok(None)
}

async fn read_notice(client: &mut tokio::io::DuplexStream, generation: u64) -> TestResult<PartyMembershipNotice> {
    loop {
        let frame = read_live_frame(client, generation).await?;
        if let Some(notice) = party_notice(&decode_wire_envelope(&frame).map_err(debug)?)? {
            return Ok(notice);
        }
    }
}

async fn check_notices(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut [AdmittedSession],
) -> TestResult {
    for peer in admitted.iter_mut().take(2) {
        peer.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(), &[6, 21, 42, 92, CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1],
        ).filter(|selected| selected.contains(CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1))
        .ok_or("party membership notice offer")?;
    }
    let observer = admitted[0];
    let generation = observer.continuity.connection_generation;
    let member = &mut admitted[1];
    let (mut server, mut client) = tokio::io::duplex(16_384);
    let serving = async { serve_admitted(&mut server, observer, owner, notice_policy()).await };
    let driving = async {
        loop {
            let frame = read_live_frame(&mut client, generation).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }

        let (result, joined) = tokio::join!(
            roundtrip(owner, member, &[Step::Query, Step::Accept, Step::Notice(PartyMembershipChange::Joined)]),
            read_notice(&mut client, generation),
        );
        assert_eq!(result?[1].disposition, PartyDisposition::Ok);
        let joined = joined?;
        assert_eq!(joined.change, PartyMembershipChange::Joined);

        let query = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: observer.continuity.next_command_id,
                command_type: COMMAND_TYPE_PARTY_QUERY,
                payload: &[],
            },
        ).map_err(debug)?;
        write_frame(&mut client, &query).await?;
        loop {
            let frame = read_live_frame(&mut client, generation).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.status, CommandStatus::Accepted);
                let roster = decode_party_result(result.payload).map_err(debug)?;
                let member_row = roster.members.iter().find(|entry| !entry.leader)
                    .ok_or("joined member in the roster")?;
                assert_eq!(joined.member_handle, member_row.handle);
                break;
            }
        }

        let (result, left) = tokio::join!(
            roundtrip(owner, member, &[Step::Leave, Step::Notice(PartyMembershipChange::Left)]),
            read_notice(&mut client, generation),
        );
        assert_eq!(result?[0].disposition, PartyDisposition::Ok);
        let left = left?;
        assert_eq!(left.change, PartyMembershipChange::Left);
        assert_eq!(left.member_handle, joined.member_handle);
        client.shutdown().await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (end, result) = tokio::time::timeout(
        Duration::from_secs(30), super::fixture::join_two(serving, driving),
    ).await?;
    result?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    Ok(())
}

async fn scenario(
    h: &Harness,
    partyskull: bool,
    reference_level: bool,
    chat: ChatCase,
    busy: Option<BusyCase>,
    notices: Option<NoticeCase>,
    hunt: Option<HuntCase>,
) -> TestResult {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let mut currents = Vec::new();
    for (character, account, session) in [(60, 63, 70), (61, 64, 71), (62, 65, 72)] {
        currents.push(
            crate::world_party_runtime_postgres_cases::committed_fresh_player(
                h, character, account, session, now,
            )
            .await?,
        );
    }
    let characters = [
        *currents[0]
            .current_character_lease()
            .character_id()
            .as_bytes(),
        *currents[1]
            .current_character_lease()
            .character_id()
            .as_bytes(),
    ];
    let third_character = *currents[2].current_character_lease().character_id().as_bytes();
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
    let activation = hunt.map(|_| {
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None)
    });
    let channel_pin = if let Some((_, pin)) = &activation {
        ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (0, 0, 0),
        )
    } else {
        ChannelContentPin::test(world)
    };
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        5,
        channel_pin,
    )
    .map_err(debug)?;
    let mut admitted = Vec::new();
    for current in &currents {
        let session = current.current_game_session_id();
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        admitted.push(AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity: SessionContinuity::FRESH,
            item_fence: crate::gameplay_transport::item_fence_of(*current),
        });
    }
    let entities = runtime.visible_entities().players;
    let targets: Vec<_> = entities
        .iter()
        .map(|p| EntityRef {
            identity: p.actor.placement_identity(),
            generation: p.generation,
        })
        .collect();
    let content = crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
        .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        currents[0].current_runtime_scope(),
        currents[0].current_scope_generation(),
        content,
    );
    let door = Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            currents[0].current_runtime_scope(),
            currents[0].current_scope_generation(),
        )
        .map_err(debug)?,
    );
    let descriptor=crate::native_admission_source::descriptor::ProducerDescriptor::new("platform-test".into(),("127.0.0.1".into(),1),"source.test".into(),"source.test".into(),
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec())],
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec())],
        rustls::pki_types::PrivateKeyDer::try_from(include_bytes!("../../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der").to_vec())?).map_err(debug)?;
    let evidence = crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
    let spells = crate::spell::cast::v1_spell_book().map_err(debug)?;
    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let runtime = Mutex::new(runtime);
    let make_owner = || {
        crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
        root: &h.root, character: &recovery, holder: &h.node, evidence: &evidence, world_id: world, channel_id: channel,
        required_capabilities: crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(&[],currents[0].current_runtime_scope(),1,"policy-1",crate::gameplay_transport::world_required_capabilities::offered_for_scope(false,None)).expect("bound"),
        runtime: &runtime, door: &door, spells: &spells, achievements: &achievements, imported_charms: &charms, room: &room,
    }.build()
    };
    if partyskull {
        let policy_revision = h.readiness_world_policy_revision().await?;
        sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,$2)").bind(world.as_bytes().as_slice()).bind(&policy_revision).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,$2,2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'party-skull-fixture')").bind(world.as_bytes().as_slice()).bind(&policy_revision).execute(&h.pool).await?;
    }
    let mut owner = make_owner();
    for a in &mut admitted {
        a.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 42])
                .ok_or("party offer")?;
    }
    if matches!(notices, Some(NoticeCase::Fanout | NoticeCase::LeaderJoined)) {
        return invite_disband::check_fanout(
            &owner, &mut admitted, targets[1], characters, h,
            matches!(notices, Some(NoticeCase::LeaderJoined)),
        ).await;
    }
    if matches!(notices, Some(NoticeCase::InviteDisband)) {
        return invite_disband::check(&owner, &mut admitted, targets[1], characters[0]).await;
    }
    if let Some(case) = busy {
        use super::party_busy_holder_fixtures::{check, check_retry};
        return match case {
            BusyCase::Existing => check(&owner, &mut admitted, &targets, h).await,
            BusyCase::JoinNotice => {
                check_retry(&owner, &mut admitted, targets[1], h).await
            }
        };
    }
    if partyskull {
        super::party_skull_fixtures::check(
            &owner,
            &mut admitted[0],
            &targets,
            &[0, 0, 0],
            &[0, 0, 0],
        )
        .await?;
        super::party_skull_fixtures::aggression(h, &targets, &characters, true).await?;
        super::party_skull_fixtures::check_situation_replacement(
            &owner, &mut admitted[1], h, &characters, targets[0],
        ).await?;
        let result = roundtrip(&owner, &mut admitted[0], &[Step::Invite(targets[1])]).await?;
        assert_eq!(result[0].disposition, PartyDisposition::Rejected);
        super::party_skull_fixtures::aggression(h, &targets, &characters, false).await?;
    }
    // Old clients and malformed payloads cannot reach the durable writer.
    let mut old = admitted[0];
    old.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6]).ok_or("old selection")?;
    roundtrip(&owner, &mut old, &[Step::Leave]).await?;
    // One GameSession keeps one command stream: the ended continuity carries into the next
    // connection, restoring the party selection for the current client.
    let selected = admitted[0].continuity.selected_capabilities;
    admitted[0].continuity = old.continuity;
    admitted[0].continuity.selected_capabilities = selected;
    roundtrip(
        &owner,
        &mut admitted[0],
        &[
            Step::Malformed,
            Step::Invite(targets[1]),
            Step::Invite(targets[2]),
        ],
    )
    .await?;
    let mut invisible = targets[1];
    invisible.generation += 1;
    let refused = roundtrip(&owner, &mut admitted[0], &[Step::Invite(invisible)]).await?;
    assert_eq!(refused[0].disposition, PartyDisposition::NotVisible);
    // Use a genuinely fresh connection: carried continuity first reconciles the original
    // bank command, which must disconnect on a stale fence before party dispatch can run.
    let mut stale = admitted[2];
    stale
        .item_fence
        .as_mut()
        .ok_or("fence")?
        .character_lease_generation = 1;
    let refused = roundtrip(&owner, &mut stale, &[Step::Leave]).await?;
    assert_eq!(refused[0].disposition, PartyDisposition::Rejected);
    // Carry the stale connection's ended continuity while keeping the current lease.
    admitted[2].continuity = stale.continuity;
    if !partyskull && !reference_level && matches!(chat, ChatCase::None) {
        // Re-invite the last invitee so the succession check still exercises the first.
        let target = targets[2];
        roundtrip(&owner, &mut admitted[0], &[Step::Revoke(target)]).await?;
        let before = roundtrip(&owner, &mut admitted[2], &[Step::Query]).await?;
        assert_eq!(before[0].invitations.len(), 1);
        admitted[0].continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 42, CAPABILITY_PARTY_REVOKE_V1])
                .ok_or("party revoke offer")?;
        let results = roundtrip(
            &owner,
            &mut admitted[0],
            &[Step::Revoke(target), Step::Revoke(target)],
        ).await?;
        assert_eq!(results[0].disposition, PartyDisposition::Ok);
        assert_eq!(results[1].disposition, PartyDisposition::NotInvited);
        let revoked = roundtrip(&owner, &mut admitted[2], &[Step::Query]).await?;
        assert!(revoked[0].invitations.is_empty());
        let unaffected = roundtrip(&owner, &mut admitted[1], &[Step::Query]).await?;
        assert_eq!(unaffected[0].invitations.len(), 1);
        let invited = roundtrip(&owner, &mut admitted[0], &[Step::Invite(target)]).await?;
        assert_eq!(invited[0].disposition, PartyDisposition::Ok);
    }
    if partyskull {
        super::party_skull_fixtures::check(
            &owner,
            &mut admitted[0],
            &targets,
            &[4, 2, 2],
            &[2, 0, 0],
        )
        .await?;
        super::party_skull_fixtures::aggression(h, &targets, &characters, true).await?;
        let result = roundtrip(&owner, &mut admitted[1], &[Step::Query, Step::Accept]).await?;
        assert_eq!(result[1].disposition, PartyDisposition::Rejected);
        super::party_skull_fixtures::aggression(h, &targets, &characters, false).await?;
    }
    if matches!(notices, Some(NoticeCase::JoinLeave)) {
        return check_notices(&owner, &mut admitted).await;
    }
    let initial_members = if matches!(hunt, Some(HuntCase::InlineRecovery(_) | HuntCase::BusyValuation | HuntCase::BusySettingsFailure)) {
        2
    } else {
        admitted.len()
    };
    let joined = if partyskull {
        super::party_leadership_push::leadership_refreshes_invitee_and_remote_successor(
            h, &owner, &mut admitted, &targets, characters,
        ).await?;
        2
    } else {
        1
    };
    for a in admitted[..initial_members].iter_mut().skip(joined) {
        let results = roundtrip(&owner, a, &[Step::Query, Step::Accept]).await?;
        assert_eq!(results[0].invitations.len(), 1);
        assert_eq!(results[1].disposition, PartyDisposition::Ok);
    }
    if let Some(case) = hunt {
        owner.active_generation = activation
            .as_ref()
            .and_then(|(controller, _)| controller.active());
        return super::analyser_hunt_fixtures::check(h, &owner, &mut admitted, case).await;
    }
    if let ChatCase::Client(drive) = chat {
        return drive(h, &owner, &mut admitted).await;
    }
    let chat_line = if matches!(chat, ChatCase::Wire) {
        Some(super::party_chat_fixtures::check(h, &owner, &mut admitted).await?)
    } else {
        None
    };
    if partyskull {
        for observer in &mut admitted {
            super::party_skull_fixtures::check(&owner, observer, &targets, &[4, 3, 3], &[2, 2, 2])
                .await?;
        }
        // Existing shared-XP durable owner preference; no committed activity: every shield blinks.
        sqlx::query("UPDATE game_parties SET shared_xp_enabled=true,revision=revision+1")
            .execute(&h.pool)
            .await?;
        super::party_skull_fixtures::check(
            &owner,
            &mut admitted[2],
            &targets,
            &[8, 7, 7],
            &[2, 2, 2],
        )
        .await?;
        sqlx::query("UPDATE game_parties SET shared_xp_enabled=false,revision=revision+1")
            .execute(&h.pool)
            .await?;
    }
    if reference_level {
        super::monster_reference_level_fixtures::check(&owner, &admitted).await?;
    }
    if partyskull {
        super::party_leadership_push::check(h, &owner, &mut admitted, &targets, characters[1])
            .await?;
        super::party_skull_fixtures::check(
            &owner,
            &mut admitted[2],
            &targets,
            &[3, 4, 3],
            &[2, 2, 2],
        )
        .await?;
    } else {
        let result = roundtrip(&owner, &mut admitted[0], &[Step::Query, Step::Pass(characters[1])]).await?;
        assert_eq!(result[0].members.len(), 3);
        assert_eq!(result[1].disposition, PartyDisposition::Ok);
    }
    let result = roundtrip(&owner, &mut admitted[0], &[Step::Query, Step::Kick(third_character)]).await?;
    assert_eq!(result[1].disposition, PartyDisposition::NotLeader);
    let result = roundtrip(&owner, &mut admitted[1], &[Step::Query, Step::Pass(characters[0])]).await?;
    assert_eq!(result[1].disposition, PartyDisposition::Ok);
    let result = roundtrip(&owner, &mut admitted[0], &[Step::Leave]).await?;
    assert_eq!(result[0].disposition, PartyDisposition::Ok);
    if let Some(line) = &chat_line {
        super::party_chat_fixtures::check_departed(&owner, &mut admitted, line).await?;
    }
    // Rebuild the production owner and all connection-local handles. SQL remains authority.
    // The Channel keeps each GameSession's command stream (SESSION-INGRESS-1), so the
    // sessions continue on their ended continuity while the party caches start empty.
    let commands = std::mem::take(
        &mut std::sync::Arc::get_mut(&mut owner.states)
            .expect("W02: isolated fixture state")
            .command_ingress,
    );
    drop(owner);
    owner = make_owner();
    std::sync::Arc::get_mut(&mut owner.states)
        .expect("W02: isolated fixture state")
        .command_ingress = commands;
    let result = roundtrip(&owner, &mut admitted[1], &[Step::Query]).await?;
    assert_eq!(result[0].members.len(), 2);
    assert_eq!(
        result[0].members.iter().find(|member| member.leader).map(|member| member.handle),
        crate::gameplay_transport::party_command::party_member_handle(admitted[1], characters[1]),
        "earliest invited member succeeds"
    );
    // Re-form three members, then exercise the current leader's kick.
    let result = roundtrip(&owner, &mut admitted[1], &[Step::Invite(targets[0])]).await?;
    assert_eq!(result[0].disposition, PartyDisposition::Ok);
    roundtrip(&owner, &mut admitted[0], &[Step::Query, Step::Accept]).await?;
    let result = roundtrip(&owner, &mut admitted[1], &[Step::Query, Step::Kick(third_character)]).await?;
    assert_eq!(result[1].disposition, PartyDisposition::Ok);
    let result = roundtrip(&owner, &mut admitted[2], &[Step::Query]).await?;
    assert!(result[0].members.is_empty());
    if partyskull {
        super::party_skull_fixtures::check(
            &owner,
            &mut admitted[2],
            &targets,
            &[11, 11, 0],
            &[0, 0, 0],
        )
        .await?;
    }
    let actor = admitted[1].runtime_actor.ok_or("actor")?;
    {
        let rt = runtime.lock().await;
        owner.states.attack.lock().await.record_hit_taken(
            &rt,
            actor,
            admitted[1].game_session_id,
            owner.owner_now(),
        );
    }
    let blocked_command = admitted[1].continuity.next_command_id;
    let blocked = roundtrip(&owner, &mut admitted[1], &[Step::Leave]).await?;
    assert_eq!(blocked[0].disposition, PartyDisposition::LogoutBlocked);
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(61))
        .ok_or("clock")?;
    // The same receipted command keeps its original refusal even after its lock expires.
    let payload = encode_party_intent(PartyIntent::Leave).map_err(debug)?;
    let mut view = crate::gameplay_transport::party_command::SessionPartyView::default();
    let replay = owner
        .party_command(
            admitted[1],
            blocked_command,
            COMMAND_TYPE_PARTY_INTENT,
            &payload,
            &mut view,
        )
        .await
        .ok_or("replay result")?;
    assert_eq!(
        decode_party_result(&replay).map_err(debug)?.disposition,
        PartyDisposition::LogoutBlocked
    );
    // Each durable PvP deadline independently bars leaving, including state restored on restart.
    let member = currents[1].current_character_lease().character_id();
    for column in ["logout_block_until", "pz_block_until", "kill_block_until"] {
        let sql = format!(
            "INSERT INTO game_character_pvp_state(character_id,world_id,{column}) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,clock_timestamp()+interval '60 seconds') ON CONFLICT(character_id) DO UPDATE SET {column}=EXCLUDED.{column},revision=game_character_pvp_state.revision+1"
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(member.as_bytes().as_slice())
            .bind(world.as_bytes().as_slice())
            .execute(&h.pool)
            .await?;
        let blocked = roundtrip(&owner, &mut admitted[1], &[Step::Leave]).await?;
        assert_eq!(blocked[0].disposition, PartyDisposition::LogoutBlocked);
        // Test fixture expiry only: production writers never lower a deadline.
        sqlx::query(
            "DELETE FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(member.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    }
    if partyskull {
        admitted[1].controller = Some(crate::gameplay_transport::connection::ControllerBinding {
            transport: currents[1].current_transport().ok_or("logout transport")?,
            account_id: id(64),
        });
        super::party_skull_fixtures::logout(&owner, &mut admitted[1]).await?;
        super::party_skull_fixtures::check(
            &owner,
            &mut admitted[0],
            &[targets[0], targets[2]],
            &[0, 0],
            &[0, 0],
        )
        .await?;
    } else {
        let result = roundtrip(&owner, &mut admitted[1], &[Step::Leave]).await?;
        assert_eq!(result[0].disposition, PartyDisposition::Ok);
    }
    let rows: (i64,i64,i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_parties),(SELECT count(*) FROM game_party_members),(SELECT count(*) FROM game_world_party_receipts)").fetch_one(&h.pool).await?;
    assert_eq!(rows.0, 0);
    assert_eq!(rows.1, 0);
    assert!(rows.2 >= 12, "native command receipts retained");
    Ok(())
}
