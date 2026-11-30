//! Drive the same real connection through a timed-out checkout and a FIFO hand-off.
use super::{TestResult, fixture::debug};
use crate::durability::DurabilityRoot;
use crate::foundation::{MessageType, decode_wire_envelope};
pub(super) use crate::gameplay_transport::connection::CommandCheckoutGate as CheckoutGate;
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::{
    COMMAND_BUSY_REFUSAL, ClientCommandValue, CommandStatus, decode_command_result,
    encode_client_command,
};
use tokio::io::DuplexStream;

pub(super) async fn snapshot_ready(client: &mut DuplexStream) -> TestResult {
    loop {
        let bytes = read_frame(client).await?;
        if decode_wire_envelope(&bytes).map_err(debug)?.message_type()
            == MessageType::SnapshotCommit
        {
            return Ok(());
        }
    }
}

pub(super) async fn round_trip(
    root: &DurabilityRoot,
    client: &mut DuplexStream,
    first_id: u64,
    command_type: u32,
    payload: &[u8],
    logout: bool,
    gate: &CheckoutGate,
) -> TestResult<Vec<u8>> {
    let mut response = Vec::new();
    // Refuse the first command while the background owner still holds the pass.
    // Then exercise the same command under short contention, on the same socket.
    for (offset, expires) in [(0, true), (1, false)] {
        let command_id = first_id + offset;
        let bytes = encode_client_command(
            1,
            &ClientCommandValue {
                command_id,
                command_type,
                payload,
            },
        )
        .map_err(debug)?;
        write_frame(client, &bytes).await?;
        tokio::time::timeout(std::time::Duration::from_secs(5), gate.ready.notified()).await?;
        root.maintain_ready_once().await?;
        root.await_ready().await?;
        let held = root.try_issue_background_semantic_pass()?;
        tokio::time::pause();
        gate.proceed.notify_one();
        // The real checkout records readiness demand before parking in the FIFO.
        // Drive only executor turns while the clock is paused.
        let attempted = (async {
            for _ in 0..10_000 {
                if root.has_ready_demand() {
                    return true;
                }
                tokio::task::yield_now().await;
            }
            false
        })
        .await;
        if expires {
            tokio::time::advance(
                crate::gameplay_transport::COMMAND_HOLDER_WINDOW
                    + std::time::Duration::from_millis(1),
            )
            .await;
        }
        tokio::time::resume();
        assert!(
            attempted,
            "command did not attempt the held PostgreSQL checkout"
        );
        let held = if expires {
            Some(held)
        } else {
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            None
        };
        loop {
            let bytes = read_frame(client).await?;
            let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
            if envelope.message_type() != MessageType::CommandResult {
                continue;
            }
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command_id);
            if expires {
                assert_eq!(result.status, CommandStatus::Rejected);
                if logout {
                    use oteryn_protocol_oteryn::logout::{LogoutResult, decode_logout_result};
                    assert_eq!(
                        decode_logout_result(result.payload).map_err(debug)?,
                        LogoutResult::Busy
                    );
                } else {
                    assert_eq!(result.payload, COMMAND_BUSY_REFUSAL);
                }
            } else {
                assert_eq!(result.status, CommandStatus::Accepted);
                response = result.payload.to_vec();
            }
            break;
        }
        if let Some(held) = held {
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        }
    }
    Ok(response)
}
