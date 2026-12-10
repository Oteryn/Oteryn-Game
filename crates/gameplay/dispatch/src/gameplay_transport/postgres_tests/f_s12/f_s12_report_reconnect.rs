use super::super::fixture::{Harness, debug, id, run};
use super::super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{AuthenticatedTransportRefV1, MessageType, decode_wire_envelope};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{
        AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome,
        FreshAdmissionAuthority, IDLE_LIVENESS, ResumeAttempt, serve_admitted,
    },
    item_fence_of,
    player_report::PlayerReportOutcome,
    tcp_tls::write_frame,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
    player_report as wire,
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn report_committed_before_ack_replays_after_resume_and_fences_the_old_generation() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "report recovery scenario panicked")??;
    println!(
        "POSTGRES_CASE_COMPLETED report_committed_before_ack_replays_after_resume_and_fences_the_old_generation"
    );
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_s12_report_reconnect", true, false)
                .await?;
        let recovery = RecoverySource::start(&harness).await?;
        prepare_owned_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
        let start = room.entry_start();
        let pin = crate::foundation::ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (start.x, start.y, start.floor),
        );
        let deps = Dependencies::with_content(
            pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&harness, &authority);
        owner.evidence = &recovery.evidence;
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?;
        admitted.item_fence = item_fence_of(current);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[wire::CAPABILITY_PLAYER_REPORT_V1],
        )
        .ok_or("report capability")?;
        owner.states.command_ingress.admit(admitted.game_session_id);

        let report = wire::PlayerReportRequest {
            kind: wire::KIND_BUG,
            category: wire::BUG_CATEGORY_MAP,
            reason: 0,
            action: 0,
            target: String::new(),
            comment: "The map marker does not match the stairs.".into(),
            map_x: 32_000,
            map_y: 31_000,
            map_floor: 7,
        };
        let payload = wire::encode_player_report_request(&report).map_err(debug)?;
        let report_command = ClientCommandValue {
            command_id: 1,
            command_type: wire::COMMAND_TYPE_PLAYER_REPORT,
            payload: &payload,
        };
        let (lost, _) = exchange(&owner, admitted, &report_command, false).await?;
        assert_eq!(lost.continuity.next_command_id, 2);
        let committed = queue(&harness).await?;
        let [(report_no, category, comment, x, y, floor)] = committed.as_slice() else {
            return Err(format!("expected one committed report, got {committed:?}").into());
        };
        assert_eq!(
            (*category, comment.as_str(), *x, *y, *floor),
            (0, report.comment.as_str(), 32_000, 31_000, 7)
        );
        assert_eq!(
            owner.lose_control(lost, Duration::ZERO, None).await,
            ControlLossResult::Recorded,
        );
        let token = RecoverySource::token(71)?;
        let resumed = owner
            .resume(ResumeAttempt {
                game_session_id: lost.game_session_id,
                recovery_material: token.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[71; 16]).map_err(debug)?,
                last_applied_server_sequence: admitted.continuity.server_sequence,
                supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
            })
            .await
            .map_err(debug)?;
        assert_eq!(
            resumed.continuity.connection_generation,
            lost.continuity.connection_generation + 1
        );
        let (_, reply) = exchange(&owner, resumed, &report_command, true).await?;
        let (status, bytes) = reply.ok_or("missing report replay")?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        assert_eq!(
            wire::decode_player_report_reply(&bytes).map_err(debug)?,
            wire::PlayerReportReply {
                code: wire::PlayerReportCode::Accepted,
                report: u64::try_from(*report_no)?,
                wait_seconds: 0
            },
        );
        // Use a fresh ordinal against the former admitted generation. A
        // retained receipt would otherwise mask a missing durable fence.
        assert!(matches!(
            owner
                .player_report_command(lost, 2, wire::COMMAND_TYPE_PLAYER_REPORT, &payload)
                .await,
            PlayerReportOutcome::Rejected
        ));
        assert_eq!(queue(&harness).await?, committed);
        let writes: (i64, i16) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_player_report_receipts), tokens FROM game_player_report_rate_buckets",
        ).fetch_one(&harness.pool).await?;
        assert_eq!(writes, (1, 2));
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

type QueueRow = (i64, i16, String, i32, i32, i16);

async fn queue(harness: &Harness) -> TestResult<Vec<QueueRow>> {
    Ok(sqlx::query_as(
        "SELECT report_no, category, comment, map_x, map_y, map_floor FROM game_player_reports ORDER BY report_no LIMIT 2",
    ).fetch_all(&harness.pool).await?)
}

pub(super) async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: &ClientCommandValue<'_>,
    read_reply: bool,
) -> TestResult<(AdmittedSession, Option<(CommandStatus, Vec<u8>)>)> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let frame = encode_client_command(admitted.continuity.connection_generation, command)?;
    write_frame(&mut client, &frame).await?;
    client.shutdown().await?;
    let end = tokio::time::timeout(
        Duration::from_secs(30),
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
    )
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("unexpected report stream end: {end:?}").into());
    };
    drop(server);
    if !read_reply {
        return Ok((ended, None));
    }
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    let mut cursor = output.as_slice();
    let mut reply = None;
    while !cursor.is_empty() {
        let len = usize::try_from(u32::from_be_bytes(cursor[..4].try_into()?))?;
        let envelope = decode_wire_envelope(&cursor[4..4 + len]).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(result.command_id, command.command_id);
            assert_eq!(
                envelope.connection_generation(),
                admitted.continuity.connection_generation
            );
            assert!(
                reply
                    .replace((result.status, result.payload.to_vec()))
                    .is_none()
            );
        }
        cursor = &cursor[4 + len..];
    }
    Ok((ended, reply))
}
