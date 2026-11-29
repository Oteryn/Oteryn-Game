//! Test-only replay transport for original server and client application bytes.
use crate::{Admission, Session, SessionError};
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// A segmented recorded byte stream admitted by the production Session.
pub struct ReplayWire {
    server: Vec<u8>,
    expected: Vec<u8>,
    state: Arc<Mutex<Position>>,
}

#[derive(Default)]
struct Position {
    read: usize,
    written: usize,
    available: usize,
    bootstrap_written: bool,
}

impl AsyncRead for ReplayWire {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?;
        let end = state.available.min(state.read + buffer.remaining());
        if state.read == end {
            return Poll::Pending;
        }
        buffer.put_slice(&self.server[state.read..end]);
        state.read = end;
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for ReplayWire {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?;
        if state.bootstrap_written {
            let end = state.written + bytes.len();
            if self.expected.get(state.written..end) != Some(bytes) {
                return Poll::Ready(Err(io::Error::other(
                    "client command differs from live capture",
                )));
            }
            state.written = end;
        }
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.state
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?
            .bootstrap_written = true;
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// Releases the next captured server segment and verifies transcript consumption.
pub struct ReplayControl {
    state: Arc<Mutex<Position>>,
    server_len: usize,
    commands_len: usize,
}

impl ReplayControl {
    /// Make the remainder of the server transcript available to the session.
    pub fn allow_remaining(&self) -> io::Result<()> {
        self.state
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?
            .available = self.server_len;
        Ok(())
    }

    /// True when the decoder consumed the complete current segment.
    pub fn segment_complete(&self) -> io::Result<bool> {
        let state = self
            .state
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?;
        Ok(state.read == state.available)
    }

    /// Require every original server and client byte through the replay boundary.
    pub fn verify_complete(&self) -> io::Result<()> {
        let state = self
            .state
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?;
        if state.read != self.server_len || state.written != self.commands_len {
            return Err(io::Error::other(
                "production replay did not consume the exact live transcript",
            ));
        }
        Ok(())
    }
}

/// Admit through the production decoder with a captured server transcript. Its
/// first segment can end before the live UI command. The recorded client bytes
/// start after ClientBootstrap so the signed grant never enters the capture.
pub async fn replay_production_path(
    server: Vec<u8>,
    expected: Vec<u8>,
    admission: Admission<'_>,
    first_boundary: usize,
) -> Result<(Session<ReplayWire>, ReplayControl), SessionError> {
    if first_boundary == 0 || first_boundary > server.len() || expected.is_empty() {
        return Err(io::Error::other(
            "production replay requires complete captured frames and commands",
        )
        .into());
    }
    let state = Arc::new(Mutex::new(Position {
        available: first_boundary,
        ..Position::default()
    }));
    let control = ReplayControl {
        state: state.clone(),
        server_len: server.len(),
        commands_len: expected.len(),
    };
    let session = Session::admit(
        ReplayWire {
            server,
            expected,
            state,
        },
        admission,
    )
    .await?;
    Ok((session, control))
}
