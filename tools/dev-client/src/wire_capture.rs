//! In-memory qualification capture at the plaintext game transport boundary.

use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const CAPTURE_LIMIT: usize = 32 * 1024 * 1024;

#[derive(Debug, Default, Clone)]
pub struct WireCapture(Arc<Mutex<Recording>>);

#[derive(Default)]
struct Recording {
    inbound: Vec<u8>,
    outbound: Vec<u8>,
    commands_enabled: bool,
    overflow: bool,
}

impl std::fmt::Debug for Recording {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.debug_struct("Recording").finish_non_exhaustive()
    }
}

impl WireCapture {
    fn append(&self, bytes: &[u8], outbound: bool) {
        let mut recording = self.0.lock().expect("wire capture mutex");
        if recording.overflow || (outbound && !recording.commands_enabled) || bytes.is_empty() {
            return;
        }
        if recording.inbound.len() + recording.outbound.len() + bytes.len() > CAPTURE_LIMIT {
            recording.overflow = true;
            return;
        }
        if outbound {
            recording.outbound.extend_from_slice(bytes);
        } else {
            recording.inbound.extend_from_slice(bytes);
        }
    }

    pub(super) fn start_commands(&self) {
        self.0.lock().expect("wire capture mutex").commands_enabled = true;
    }

    /// Consume the captured bytes after closing the recorded session.
    pub fn finish(self) -> io::Result<(Vec<u8>, Vec<u8>)> {
        let recording = Arc::try_unwrap(self.0)
            .map_err(|_| io::Error::other("recorded session must be closed before exporting"))?
            .into_inner()
            .map_err(io::Error::other)?;
        if recording.overflow || recording.inbound.is_empty() || recording.outbound.is_empty() {
            return Err(io::Error::other(
                "missing or oversized qualification wire capture",
            ));
        }
        Ok((recording.inbound, recording.outbound))
    }
}

#[derive(Debug)]
pub struct QualificationStream<S> {
    inner: S,
    capture: Option<WireCapture>,
}

impl<S> QualificationStream<S> {
    pub(super) fn new(inner: S, capture: Option<WireCapture>) -> Self {
        Self { inner, capture }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for QualificationStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buffer.filled().len();
        let result = Pin::new(&mut this.inner).poll_read(cx, buffer);
        if matches!(result, Poll::Ready(Ok(()))) {
            if let Some(capture) = &this.capture {
                capture.append(&buffer.filled()[before..], false);
            }
        }
        result
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for QualificationStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let result = Pin::new(&mut this.inner).poll_write(cx, bytes);
        if let Poll::Ready(Ok(count)) = result {
            if let Some(capture) = &this.capture {
                capture.append(&bytes[..count], true);
            }
        }
        result
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}
