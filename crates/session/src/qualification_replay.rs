//! Replay over the production session using application bytes recorded from a live connection.

use crate::read_frame;

pub type ReplaySession<'a, 'wire> =
    crate::Session<tokio::io::Join<&'a mut &'wire [u8], &'a mut Vec<u8>>>;

/// Admit over the captured wire bytes using the production decoder and Session. The row
/// supplies the shipped UI driver and its rendered result. Use original capture admission
/// parameters and exclude the sensitive ClientBootstrap bytes from `expected_commands`.
pub async fn replay_production_path<R>(
    server_wire: &[u8],
    expected_commands: &[u8],
    admission: crate::Admission<'_>,
    drive_ui: impl AsyncFnOnce(&mut ReplaySession<'_, '_>) -> Result<R, Box<dyn std::error::Error>>,
) -> Result<R, Box<dyn std::error::Error>> {
    if server_wire.is_empty() || expected_commands.is_empty() {
        return Err("production replay requires captured server frames and client commands".into());
    }
    let mut unread = server_wire;
    let mut outgoing = Vec::new();
    let rendered = {
        let transport = tokio::io::join(&mut unread, &mut outgoing);
        let mut session = crate::Session::admit(transport, admission).await?;
        drive_ui(&mut session).await?
    };
    if !unread.is_empty() {
        return Err(format!(
            "production replay left {} unread server bytes",
            unread.len()
        )
        .into());
    }
    let mut sent = outgoing.as_slice();
    read_frame(&mut sent).await?; // Session's ClientBootstrap.
    if sent != expected_commands {
        return Err("production replay client commands differ from the capture".into());
    }
    Ok(rendered)
}
