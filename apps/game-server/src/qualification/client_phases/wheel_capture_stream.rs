use std::fmt;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Debug)]
pub(super) struct FrameBoundaryEof;

impl fmt::Display for FrameBoundaryEof {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("EOF between frames")
    }
}

impl std::error::Error for FrameBoundaryEof {}

/// Tracks bytes delivered to Session so an EOF can carry framing context.
/// Session still validates frame lengths and decodes every frame.
pub struct CaptureStream<S> {
    stream: S,
    prefix: [u8; 4],
    prefix_read: usize,
    body_remaining: usize,
}

impl<S> CaptureStream<S> {
    pub fn new(stream: S) -> Self {
        Self {
            stream,
            prefix: [0; 4],
            prefix_read: 0,
            body_remaining: 0,
        }
    }

    fn observe(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            if self.body_remaining != 0 {
                let consumed = self.body_remaining.min(bytes.len());
                self.body_remaining -= consumed;
                bytes = &bytes[consumed..];
            } else {
                let consumed = (self.prefix.len() - self.prefix_read).min(bytes.len());
                let end = self.prefix_read + consumed;
                self.prefix[self.prefix_read..end].copy_from_slice(&bytes[..consumed]);
                self.prefix_read = end;
                bytes = &bytes[consumed..];
                if self.prefix_read == self.prefix.len() {
                    self.body_remaining = u32::from_be_bytes(self.prefix) as usize;
                    self.prefix_read = 0;
                }
            }
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for CaptureStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let reading = buf.remaining() != 0;
        let result = ready!(Pin::new(&mut this.stream).poll_read(cx, buf));
        let bytes = &buf.filled()[before..];
        this.observe(bytes);
        // A bare transport EOF can be surfaced as UnexpectedEof by TLS.
        let eof = bytes.is_empty()
            && match &result {
                Ok(()) => true,
                Err(error) => error.kind() == io::ErrorKind::UnexpectedEof,
            };
        if eof && reading && this.prefix_read == 0 && this.body_remaining == 0 {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                FrameBoundaryEof,
            )));
        }
        Poll::Ready(result)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for CaptureStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().stream).poll_write(cx, bytes)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}
