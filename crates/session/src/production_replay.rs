//! Drive an admitted production session over an immutable captured transcript.
use crate::{Admission, Session};
use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, Join, ReadBuf};

type ReplayResult<T> = Result<T, Box<dyn std::error::Error>>;

/// The capture ends at a deliberate observation boundary, so no network EOF is fabricated.
pub struct CaptureReader<'a>(&'a [u8]);

impl AsyncRead for CaptureReader<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.0.is_empty() {
            return Poll::Pending;
        }
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

pub type ReplaySession<'a, 'wire> = Session<Join<&'a mut CaptureReader<'wire>, &'a mut Vec<u8>>>;

pub async fn replay_production_path<R>(
    server_wire: &[u8],
    expected_commands: &[u8],
    admission: Admission<'_>,
    drive_ui: impl AsyncFnOnce(&mut ReplaySession<'_, '_>) -> ReplayResult<R>,
) -> ReplayResult<R> {
    if server_wire.is_empty() || expected_commands.is_empty() {
        return Err("production replay requires captured frames and commands".into());
    }
    let mut unread = CaptureReader(server_wire);
    let mut outgoing = Vec::new();
    let rendered = {
        let mut session =
            Session::admit(tokio::io::join(&mut unread, &mut outgoing), admission).await?;
        drive_ui(&mut session).await?
    };
    if !unread.0.is_empty() {
        return Err(format!("production replay left {} unread bytes", unread.0.len()).into());
    }
    let mut sent = outgoing.as_slice();
    crate::read_frame(&mut sent).await?;
    if sent != expected_commands {
        return Err("production replay output differs from captured commands".into());
    }
    Ok(rendered)
}
