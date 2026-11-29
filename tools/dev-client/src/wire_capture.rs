//! Qualification-only recording at the plaintext TLS stream boundary.

use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Clone, Default)]
pub struct WireCapture(Arc<Mutex<CaptureState>>);

#[derive(Default)]
struct CaptureState {
    received: Vec<u8>,
    sent: Vec<u8>,
    admitted: bool,
    overflowed: bool,
    finished: bool,
}

impl WireCapture {
    /// Return exactly the consumed server bytes and sent post-bootstrap bytes.
    pub fn finish(self) -> io::Result<(Vec<u8>, Vec<u8>)> {
        let mut state = self
            .0
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?;
        if state.finished {
            return Err(io::Error::other("wire capture was already finished"));
        }
        state.finished = true;
        if state.overflowed {
            return Err(io::Error::other(
                "qualification wire capture exceeded 16 MiB",
            ));
        }
        Ok((
            std::mem::take(&mut state.received),
            std::mem::take(&mut state.sent),
        ))
    }

    pub(super) fn admitted(&self) -> io::Result<()> {
        self.0
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?
            .admitted = true;
        Ok(())
    }

    fn append(&self, outgoing: bool, bytes: &[u8]) -> io::Result<()> {
        let mut state = self
            .0
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?;
        if (outgoing && !state.admitted) || state.overflowed || state.finished {
            return Ok(());
        }
        if state.received.len() + state.sent.len() + bytes.len() > 16 * 1024 * 1024 {
            state.overflowed = true;
            return Ok(());
        }
        if outgoing {
            state.sent.extend_from_slice(bytes);
        } else {
            state.received.extend_from_slice(bytes);
        }
        Ok(())
    }
}

pub struct ObservedStream {
    pub(super) stream: oteryn_session_tcp::TcpTlsStream,
    pub(super) capture: Option<WireCapture>,
}

impl std::fmt::Debug for ObservedStream {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ObservedStream")
            .finish_non_exhaustive()
    }
}

impl AsyncRead for ObservedStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let offset = buf.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = result
            && let Some(capture) = &self.capture
        {
            capture.append(false, &buf.filled()[offset..])?;
        }
        result
    }
}

impl AsyncWrite for ObservedStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, buf);
        if let Poll::Ready(Ok(written)) = result
            && let Some(capture) = &self.capture
        {
            capture.append(true, &buf[..written])?;
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
