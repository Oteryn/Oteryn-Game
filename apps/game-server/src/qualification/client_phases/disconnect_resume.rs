//! Recovery over a fresh real TLS connection using the existing server protocol.
use super::*;

pub(super) async fn recover(
    client: oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    expected_after_step: Option<ActorPosition>,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    Ok(recover_inner(
        client,
        clients,
        Disconnect::PendingStep(expected_after_step),
    )
    .await?
    .0)
}

pub(super) async fn recover_idle(
    client: oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<(oteryn_dev_client::DevClientSession, tokio::time::Instant)> {
    recover_inner(client, clients, Disconnect::Idle).await
}

#[derive(Clone, Copy)]
enum Disconnect {
    Idle,
    PendingStep(Option<ActorPosition>),
}

async fn recover_inner(
    client: oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    disconnect: Disconnect,
) -> TestResult<(oteryn_dev_client::DevClientSession, tokio::time::Instant)> {
    let session = *client.join_snapshot().game_session_id.as_bytes();
    let position = client.world_spatial().actor_position;
    let next = client.next_command_id();
    let sequence = client.last_server_sequence();
    let admissions = committed_admissions(clients.url).await?;
    let previous = match disconnect {
        Disconnect::PendingStep(_) => {
            let state = client.disconnect_after_step(StepDirection::West).await?;
            evidence("mechanic=disconnect_resume phase=pending_step_written_transport_dropped");
            state
        }
        Disconnect::Idle => {
            let state = client.disconnect_gracefully(Duration::from_secs(3)).await?;
            evidence("mechanic=disconnect_resume phase=idle_transport_closed");
            state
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
    let tag = match disconnect {
        Disconnect::Idle => 0x73,
        Disconnect::PendingStep(_) => 0x72,
    };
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
    let (expected_next, expected_after_step) = match disconnect {
        Disconnect::PendingStep(expected) => (
            next.checked_add(1).ok_or("pending step id exhausted")?,
            expected,
        ),
        Disconnect::Idle => (next, None),
    };
    let after_admissions = committed_admissions(clients.url).await?;
    if resumed.join_snapshot().game_session_id.as_bytes() != &session
        || (resumed.world_spatial().actor_position != position
            && Some(resumed.world_spatial().actor_position) != expected_after_step)
        || resumed.next_command_id() != expected_next
        || resumed.last_server_sequence() < sequence
        || after_admissions != admissions
    {
        return Err(format!("dev client recovery continuity failed: same_session={} position={:?} expected={position:?}/{expected_after_step:?} next={}/{} server_sequence={}/{} admissions={after_admissions}/{admissions}", resumed.join_snapshot().game_session_id.as_bytes() == &session, resumed.world_spatial().actor_position, resumed.next_command_id(), expected_next, resumed.last_server_sequence(), sequence).into());
    }
    if matches!(disconnect, Disconnect::PendingStep(_)) {
        client_party::party(&mut resumed).await?;
        if resumed.next_command_id() <= next || resumed.last_server_sequence() <= sequence {
            return Err("resumed command did not advance the original sequence".into());
        }
    }
    let state = match disconnect {
        Disconnect::Idle => "idle_resumed",
        Disconnect::PendingStep(_) => "pending_step_resumed",
    };
    evidence(&format!(
        "mechanic=disconnect_resume state={state} position={:?} next_command_id={} server_sequence={} admissions={admissions}",
        resumed.world_spatial().actor_position,
        resumed.next_command_id(),
        resumed.last_server_sequence()
    ));
    Ok((resumed, resume_joined))
}
