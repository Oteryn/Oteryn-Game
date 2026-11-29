//! Opt-in capture of the original application bytes on a qualification TLS stream.
use oteryn_session_tcp::TcpTlsStream;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, Default)]
pub struct WireCapture(Arc<Mutex<Capture>>);

#[derive(Debug, Default)]
struct Capture {
    server: Vec<u8>,
    commands: Vec<u8>,
    admitted: bool,
    overflow: bool,
    finished: bool,
}

impl WireCapture {
    fn update<T>(&self, action: impl FnOnce(&mut Capture) -> T) -> T {
        let mut capture = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        action(&mut capture)
    }

    pub fn boundary(&self) -> (usize, usize) {
        self.update(|capture| (capture.server.len(), capture.commands.len()))
    }

    pub fn finish(self) -> Option<(Vec<u8>, Vec<u8>)> {
        self.update(|capture| {
            capture.finished = true;
            (!capture.overflow).then(|| {
                (
                    std::mem::take(&mut capture.server),
                    std::mem::take(&mut capture.commands),
                )
            })
        })
    }

    pub(super) fn admitted(&self) {
        self.update(|capture| capture.admitted = true);
    }
}

#[derive(Debug)]
pub struct CapturedTransport {
    tls: TcpTlsStream,
    capture: Option<WireCapture>,
}

impl CapturedTransport {
    pub(super) fn new(tls: TcpTlsStream, capture: Option<WireCapture>) -> Self {
        Self { tls, capture }
    }
}

impl Capture {
    fn append(&mut self, incoming: bool, bytes: &[u8]) {
        // ClientBootstrap carries credentials and is never recorded.
        if self.finished || self.overflow || (!incoming && !self.admitted) {
            return;
        }
        let output = if incoming {
            &mut self.server
        } else {
            &mut self.commands
        };
        if output.len().saturating_add(bytes.len()) > MAX_BYTES {
            self.overflow = true;
        } else {
            output.extend_from_slice(bytes);
        }
    }
}

impl AsyncRead for CapturedTransport {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        let poll = Pin::new(&mut self.tls).poll_read(context, buffer);
        if let Poll::Ready(Ok(())) = &poll
            && let Some(capture) = &self.capture
        {
            capture.update(|capture| capture.append(true, &buffer.filled()[before..]));
        }
        poll
    }
}

impl AsyncWrite for CapturedTransport {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        let poll = Pin::new(&mut self.tls).poll_write(context, buffer);
        if let Poll::Ready(Ok(written)) = &poll
            && let Some(capture) = &self.capture
        {
            capture.update(|capture| capture.append(false, &buffer[..*written]));
        }
        poll
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tls).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tls).poll_shutdown(context)
    }
}
