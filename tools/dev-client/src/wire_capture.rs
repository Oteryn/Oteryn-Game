//! Opt-in recording of plaintext bytes read from a qualification TLS connection.
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const MAX_CAPTURE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct WireCapture {
    received: Arc<Mutex<Buffer>>,
    sent: Arc<Mutex<Buffer>>,
}

#[derive(Debug)]
enum Buffer {
    Disabled,
    Enabled(Vec<u8>),
    Overflow,
}

impl Buffer {
    fn bytes(&self) -> io::Result<Vec<u8>> {
        match self {
            Self::Enabled(bytes) => Ok(bytes.clone()),
            Self::Disabled => Err(io::Error::other("qualification wire capture was not armed")),
            Self::Overflow => Err(io::Error::other(
                "qualification wire capture exceeded its size limit",
            )),
        }
    }

    fn append(&mut self, bytes: &[u8]) {
        if let Self::Enabled(buffer) = self {
            if bytes.len() > MAX_CAPTURE_BYTES - buffer.len() {
                *self = Self::Overflow;
            } else {
                buffer.extend_from_slice(bytes);
            }
        }
    }
}

impl Default for WireCapture {
    fn default() -> Self {
        Self::new()
    }
}

impl WireCapture {
    pub fn new() -> Self {
        Self {
            received: Arc::new(Mutex::new(Buffer::Enabled(Vec::new()))),
            sent: Arc::new(Mutex::new(Buffer::Disabled)),
        }
    }

    pub fn snapshot(&self) -> io::Result<Vec<u8>> {
        self.received.lock().unwrap().bytes()
    }

    /// Only arm writes after the live admission grant has already been sent.
    pub fn arm_command(&self) {
        *self.sent.lock().unwrap() = Buffer::Enabled(Vec::new());
    }

    pub fn stop_command(&self) -> io::Result<Vec<u8>> {
        std::mem::replace(&mut *self.sent.lock().unwrap(), Buffer::Disabled).bytes()
    }
}

/// Client writes are recorded only once the admitted client explicitly arms the capture.
#[derive(Debug)]
pub struct QualificationStream<S>(pub(crate) S, pub(crate) Option<WireCapture>);

impl<S: AsyncRead + Unpin> AsyncRead for QualificationStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let result = Pin::new(&mut this.0).poll_read(cx, buf);
        if let (Poll::Ready(Ok(())), Some(capture)) = (&result, &this.1) {
            capture
                .received
                .lock()
                .unwrap()
                .append(&buf.filled()[before..]);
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
        let result = Pin::new(&mut this.0).poll_write(cx, bytes);
        if let (Poll::Ready(Ok(written)), Some(capture)) = (&result, &this.1) {
            capture.sent.lock().unwrap().append(&bytes[..*written]);
        }
        result
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().0).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().0).poll_shutdown(cx)
    }
}
