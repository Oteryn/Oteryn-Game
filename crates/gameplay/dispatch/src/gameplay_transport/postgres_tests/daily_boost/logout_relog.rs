use super::*;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{GameSessionState, MessageType, decode_wire_envelope};
use crate::gameplay_transport::composed_admission::{CONDITION_RELEASE_PROBE, HolderCheckoutProbe};
use crate::gameplay_transport::connection::{
    AFTER_COMMAND_INPUT_GUARDS, AdmittedSession, ConnectionEnd, ControllerBinding, IDLE_LIVENESS,
    SessionContinuity, serve_admitted,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::gameplay_transport::{
    ComposedFreshAdmission, HOLDER_TICKET_REGISTERED, fixture_checkout,
};
use oteryn_protocol_oteryn::logout::{
    CAPABILITY_LOGOUT_V1, COMMAND_TYPE_LOGOUT_INTENT, LogoutResult, decode_logout_result,
};
use oteryn_protocol_oteryn::{ClientCommandValue, decode_command_result, encode_client_command};
use std::{cell::Cell, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncWriteExt, DuplexStream},
    sync::Notify,
};

#[test]
fn daily_boost_query_after_logout_and_relogin_under_holder_contention_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("daily-boost-logout-relog", || {
        scenario(Case::LogoutRelog)
    })
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    expected: &[u8],
) -> TestResult {
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let previous = admitted.game_session_id;
    let current = store.current_session(previous).await?;
    let actor = admitted.runtime_actor.ok_or("daily boost actor")?;
    admitted.controller = Some(ControllerBinding {
        account_id: id(40),
        transport: current.current_transport().ok_or("active transport")?,
    });
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &crate::gameplay_transport::daily_boost::offered(owner.offered_capabilities(), true),
        &[CAPABILITY_DAILY_BOOST_V1, CAPABILITY_LOGOUT_V1],
    )
    .ok_or("Daily Boost and logout capabilities")?;
    let fence = owner
        .current_quest_fence_durable(previous)
        .await?
        .ok_or("logout fence")?;
    assert!(owner.track_restored(previous, actor, &AdmissionPosition::FirstLogin, fence));

    let release = Arc::new(HolderCheckoutProbe::default());
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = CONDITION_RELEASE_PROBE.scope(
        Cell::new(Some(Arc::clone(&release))),
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
    );
    let drive = async {
        snapshot(&mut client).await?;
        let first = admitted.continuity.next_command_id;
        for id in [first, first + 1] {
            send(&mut client, admitted, id, COMMAND_TYPE_DAILY_BOOST_QUERY).await?;
            assert_eq!(
                reply(&mut client, id).await?,
                (CommandStatus::Accepted, expected.to_vec())
            );
        }
        let id = first + 2;
        send(&mut client, admitted, id, COMMAND_TYPE_LOGOUT_INTENT).await?;
        release.contend_until_waiting(&h.root).await?;
        let (status, bytes) = reply(&mut client, id).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_logout_result(&bytes).map_err(debug)?,
            LogoutResult::Accepted
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let ((), end) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(drive, async { Ok(serving.await) })
    })
    .await??;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
        "{end:?}"
    );
    assert_eq!(
        store.current_session(previous).await?.session_state(),
        GameSessionState::Terminal
    );

    let successor = super::super::full_world_support::relogin(h).await?;
    assert_ne!(successor, previous);
    let current = store.current_session(successor).await?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(successor).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, successor, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        actor
    };
    let fresh = AdmittedSession {
        game_session_id: successor,
        runtime_actor: Some(actor),
        item_fence: crate::gameplay_transport::item_fence_of(current),
        controller: Some(ControllerBinding {
            account_id: id(40),
            transport: current.current_transport().ok_or("successor transport")?,
        }),
        continuity: SessionContinuity {
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..admitted
    };
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let queued = Arc::new(Notify::new());
    let serving = AFTER_COMMAND_INPUT_GUARDS.scope(
        Arc::clone(&barrier),
        HOLDER_TICKET_REGISTERED.scope(
            Arc::clone(&queued),
            serve_admitted(&mut server, fresh, owner, IDLE_LIVENESS),
        ),
    );
    let drive = async {
        snapshot(&mut client).await?;
        let id = fresh.continuity.next_command_id;
        send(&mut client, fresh, id, COMMAND_TYPE_DAILY_BOOST_QUERY).await?;
        barrier.0.notified().await;
        super::super::maintain_authority_ready(owner).await;
        let held = fixture_checkout(h.root.checkout_semantic_pass()).map_err(debug)?;
        barrier.1.notify_one();
        queued.notified().await;
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        assert_eq!(
            reply(&mut client, id).await?,
            (CommandStatus::Accepted, expected.to_vec())
        );
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let ((), end) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(drive, async { Ok(serving.await) })
    })
    .await??;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(())
}

async fn snapshot(client: &mut DuplexStream) -> TestResult {
    loop {
        let frame = read_frame(client).await?;
        if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
            return Ok(());
        }
    }
}

async fn send(
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    command_type: u32,
) -> TestResult {
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type,
            payload: &[],
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    Ok(())
}

async fn reply(client: &mut DuplexStream, id: u64) -> TestResult<(CommandStatus, Vec<u8>)> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}
