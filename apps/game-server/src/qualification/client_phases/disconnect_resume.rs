//! Recovery over a fresh real TLS connection using the existing server protocol.
use super::*;

pub(super) async fn recover_checked(
    client: oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    expected_after_step: ActorPosition,
    collateral: &mut client_world::client_row_s15b::Collateral,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    Ok(recover_inner(
        client,
        clients,
        Disconnect::PendingStep(expected_after_step, collateral),
    )
    .await?
    .0)
}

pub(super) async fn recover(
    client: oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    expected_after_step: Option<ActorPosition>,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    Ok(recover_inner(client, clients, Disconnect::UnobservedStep(expected_after_step)).await?.0)
}

pub(super) async fn recover_idle(
    client: oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<(oteryn_dev_client::DevClientSession, tokio::time::Instant)> {
    recover_inner(client, clients, Disconnect::Idle).await
}

enum Disconnect<'a> {
    UnobservedStep(Option<ActorPosition>),
    Idle,
    PendingStep(ActorPosition, &'a mut client_world::client_row_s15b::Collateral),
}

async fn recover_inner(
    mut client: oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    disconnect: Disconnect<'_>,
) -> TestResult<(oteryn_dev_client::DevClientSession, tokio::time::Instant)> {
    let session = *client.join_snapshot().game_session_id.as_bytes();
    let position = client.world_spatial().actor_position;
    let next = client.next_command_id();
    let sequence = client.last_server_sequence();
    let admissions = committed_admissions(clients.url).await?;
    let (previous, expected_position, alternate_position, expected_next, marker_sequence, tag) = match disconnect {
        Disconnect::UnobservedStep(alternate) => {
            let state = client.disconnect_after_step(StepDirection::West).await?;
            evidence("mechanic=disconnect_resume phase=pending_step_written_transport_dropped");
            (state, position, alternate, next.checked_add(1).ok_or("step ID exhausted")?, sequence, 0x72)
        }
        Disconnect::PendingStep(expected, collateral) => {
            let checkpoint = client.session_mut().recovery_checkpoint();
            let reply = client.step(StepDirection::West).await?;
            evidence(&format!(
                "mechanic=disconnect_resume phase=step_reply from={position:?} expected={expected:?} command_id={} server_sequence={} status={:?} disposition={:?}",
                reply.command_id, reply.result_server_sequence, reply.status, reply.disposition
            ));
            if reply.command_id != next
                || reply.status != oteryn_protocol_oteryn::CommandStatus::Accepted
                || reply.disposition != StepDisposition::Moved
                || reply.world_spatial_delta.is_none()
                || client.world_spatial().actor_position != expected
            {
                return Err(format!("recovery STEP marker mismatch: {reply:?}").into());
            }
            collateral.take_checked_events(&mut client)?;
            let marker_sequence = client.last_server_sequence();
            client.disconnect_gracefully(Duration::from_secs(3)).await?;
            (checkpoint, expected, None, next.checked_add(1).ok_or("step ID exhausted")?, marker_sequence, 0x72)
        }
        Disconnect::Idle => {
            let state = client.disconnect_gracefully(Duration::from_secs(3)).await?;
            evidence("mechanic=disconnect_resume phase=idle_transport_closed");
            (state, position, None, next, sequence, 0x73)
        }
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        if matches!(
            session_loss_row(clients.url, session).await?,
            Some((1, _, _))
        ) {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("dev client never became reconnectable".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    evidence("mechanic=disconnect_resume phase=durable_loss_observed");
    let generation = platform_generation(clients.descriptor, &clients.accounts[1]).await?;
    // A journey can recover both a pending STEP and a later idle loss.
    // Recovery grants are single-use, including their attempt references.
    let (nonce, _) = client_world::fresh_grant_material(tag)?;
    let token = sign_recovery(
        clients.recovery,
        &clients.accounts[1],
        &clients.characters[1],
        &clients.world,
        generation,
        now_seconds()?,
        nonce,
    );
    let mut resumed = oteryn_dev_client::resume_session(
        oteryn_dev_client::RecoveryTransport {
            address: clients.address,
            server_name: "localhost",
            root_certificate: clients.certificate,
            deadline: Duration::from_secs(20),
        },
        previous,
        oteryn_dev_client::Recovery {
            reconnect_material: token.as_bytes(),
            schema_revision: 1,
            client_build_id: "oteryn-dev-client/recovery-qualification",
            deadline: Duration::from_secs(20),
            appearance_items: None,
        },
    )
    .await?;
    let resume_joined = tokio::time::Instant::now();
    evidence("mechanic=disconnect_resume phase=replacement_transport_joined");
    let after_admissions = committed_admissions(clients.url).await?;
    if resumed.join_snapshot().game_session_id.as_bytes() != &session
        || (resumed.world_spatial().actor_position != expected_position
            && Some(resumed.world_spatial().actor_position) != alternate_position)
        || resumed.next_command_id() != expected_next
        || resumed.last_server_sequence() < marker_sequence
        || after_admissions != admissions
    {
        return Err(format!("dev client recovery continuity failed: same_session={} position={:?} expected={expected_position:?} next={}/{} server_sequence={}/{} admissions={after_admissions}/{admissions}", resumed.join_snapshot().game_session_id.as_bytes() == &session, resumed.world_spatial().actor_position, resumed.next_command_id(), expected_next, resumed.last_server_sequence(), marker_sequence).into());
    }
    if tag == 0x72 {
        client_party::party(&mut resumed).await?;
        if resumed.next_command_id() <= next || resumed.last_server_sequence() <= marker_sequence {
            return Err("resumed command did not advance the original sequence".into());
        }
    }
    let state = if tag == 0x72 { "pending_step_resumed" } else { "idle_resumed" };
    evidence(&format!(
        "mechanic=disconnect_resume state={state} position={:?} next_command_id={} server_sequence={} admissions={admissions}",
        resumed.world_spatial().actor_position,
        resumed.next_command_id(),
        resumed.last_server_sequence()
    ));
    Ok((resumed, resume_joined))
}
