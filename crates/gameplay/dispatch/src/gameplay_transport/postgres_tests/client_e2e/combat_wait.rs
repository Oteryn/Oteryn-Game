use oteryn_session::Session;
use std::time::Duration;
use tokio::io::DuplexStream;

pub(super) async fn for_client_state(
    client: &mut Session<DuplexStream>,
    state: &'static str,
    ready: impl Fn(&Session<DuplexStream>) -> bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
    while !ready(client) {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!("timed out waiting for client {state}").into());
        }
        match client.wait_for_events(remaining).await {
            Ok(_) => {}
            Err(oteryn_session::SessionError::Timeout("pushed domain event")) => {
                return Err(format!("timed out waiting for client {state}").into());
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}
