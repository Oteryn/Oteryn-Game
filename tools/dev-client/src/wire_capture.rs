//! Bounded recording of the original plaintext on a qualification TLS transport.
use super::TcpTlsStream;
use std::{
    fmt, io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const MAX_CAPTURE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Default)]
pub struct WireCapture(Arc<Mutex<Transcript>>);

#[derive(Default)]
struct Transcript {
    server: Vec<u8>,
    commands: Vec<u8>,
    record_commands: bool,
    overflow: bool,
}

impl WireCapture {
    pub fn take(self) -> io::Result<(Vec<u8>, Vec<u8>)> {
        let mut capture = self.0.lock().expect("wire capture lock");
        if capture.overflow {
            return Err(io::Error::other(
                "qualification wire capture exceeded its bound",
            ));
        }
        Ok((
            std::mem::take(&mut capture.server),
            std::mem::take(&mut capture.commands),
        ))
    }

    pub(super) fn admitted(&self) {
        self.0.lock().expect("wire capture lock").record_commands = true;
    }

    fn record(&self, bytes: &[u8], outgoing: bool) {
        let mut capture = self.0.lock().expect("wire capture lock");
        if capture.overflow || (outgoing && !capture.record_commands) {
            return;
        }
        let target = if outgoing {
            &mut capture.commands
        } else {
            &mut capture.server
        };
        if bytes.len() > MAX_CAPTURE_BYTES - target.len() {
            capture.overflow = true;
        } else {
            target.extend_from_slice(bytes);
        }
    }
}

pub struct QualificationStream {
    stream: TcpTlsStream,
    capture: Option<WireCapture>,
}

impl QualificationStream {
    pub(super) fn new(stream: TcpTlsStream, capture: Option<WireCapture>) -> Self {
        Self { stream, capture }
    }
}

impl fmt::Debug for QualificationStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QualificationStream")
            .finish_non_exhaustive()
    }
}

impl AsyncRead for QualificationStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buf);
        if let (Poll::Ready(Ok(())), Some(capture)) = (&result, &self.capture) {
            capture.record(&buf.filled()[before..], false);
        }
        result
    }
}

impl AsyncWrite for QualificationStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, buf);
        if let (Poll::Ready(Ok(count)), Some(capture)) = (&result, &self.capture) {
            capture.record(&buf[..*count], true);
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
