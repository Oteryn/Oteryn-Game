// Shared client e2e waits. Mounted once by support/client_e2e_wait.rs; `include!` rejects
// inner doc comments, so these stay plain comments.
use crate::durability::observe_checkout_refusal;
use crate::gameplay_transport::ComposedFreshAdmission;
use oteryn_session::{Session, SessionError, SessionEvent};
use std::time::Duration;
use tokio::io::DuplexStream;

/// Collects pushed events until `ready` accepts the client and everything received so far.
// Some shards carry no case that calls this.
#[allow(dead_code)]
pub(super) async fn for_events(
    client: &mut Session<DuplexStream>,
    state: &'static str,
    ready: impl Fn(&Session<DuplexStream>, &[SessionEvent]) -> bool,
) -> Result<Vec<SessionEvent>, Box<dyn std::error::Error>> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
    let mut events = client.take_events();
    while !ready(client, &events) {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!("timed out waiting for client {state}").into());
        }
        match client.wait_for_events(remaining).await {
            Ok(more) => events.extend(more),
            Err(SessionError::Timeout("pushed domain event")) => {
                return Err(format!("timed out waiting for client {state}").into());
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(events)
}

/// Writes every due last position while the client stays serviced.
// Some shards carry no case that calls this.
#[allow(dead_code)]
pub(super) async fn checkpoint_positions(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    peer: &mut Session<DuplexStream>,
) -> Result<(), Box<dyn std::error::Error>> {
    // A failed batch stays due. Retry only when that attempt observed a refused checkout,
    // since the live connection can take the holder between the fence read and the write.
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let (failed, busy) =
                observe_checkout_refusal(owner.write_due_last_positions(true)).await;
            if failed == 0 || busy.is_none() {
                assert_eq!(failed, 0, "position checkpoint");
                return Ok(());
            }

            peer.service_liveness(Duration::from_millis(50)).await?;
            if let Err(error) = owner.root.await_ready().await
                && !error.is_holder_unavailable()
            {
                return Err(error.into());
            }
        }
    })
    .await
    .map_err(|_| "timed out waiting for the position checkpoint")?
}
