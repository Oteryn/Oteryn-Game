//! Optional recording of the plaintext wire observed by the TLS dev client.
use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Clone, Debug, Default)]
pub struct WireCapture(Arc<Mutex<WireBytes>>);

#[derive(Debug, Default)]
struct WireBytes {
    incoming: Vec<u8>,
    outgoing: Vec<u8>,
}

impl WireCapture {
    /// Read the server bytes and post-admission client bytes captured so far.
    pub fn into_bytes(self) -> io::Result<(Vec<u8>, Vec<u8>)> {
        let bytes = Arc::try_unwrap(self.0)
            .map_err(|_| io::Error::other("capture transport is still open"))?
            .into_inner()
            .map_err(|_| io::Error::other("capture lock poisoned"))?;
        Ok((bytes.incoming, bytes.outgoing))
    }
}

/// Records only successful reads/writes of the wrapped stream. Client bootstrap
/// writing is deliberately excluded, since it contains the admission credential.
#[derive(Debug)]
pub struct CaptureStream<S> {
    inner: S,
    capture: Option<WireCapture>,
    server_started: bool,
}

impl<S> CaptureStream<S> {
    pub(super) fn new(inner: S, capture: Option<WireCapture>) -> Self {
        Self {
            inner,
            capture,
            server_started: false,
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for CaptureStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let stream = self.get_mut();
        let before = buf.filled().len();
        match Pin::new(&mut stream.inner).poll_read(cx, buf) {
            Poll::Ready(Ok(())) => {
                let read = &buf.filled()[before..];
                stream.server_started |= !read.is_empty();
                if let Some(capture) = &stream.capture {
                    capture
                        .0
                        .lock()
                        .map_err(|_| io::Error::other("capture lock poisoned"))?
                        .incoming
                        .extend_from_slice(read);
                }
                Poll::Ready(Ok(()))
            }
            result => result,
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for CaptureStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let stream = self.get_mut();
        match Pin::new(&mut stream.inner).poll_write(cx, bytes) {
            Poll::Ready(Ok(written)) => {
                if stream.server_started
                    && let Some(capture) = &stream.capture
                {
                    capture
                        .0
                        .lock()
                        .map_err(|_| io::Error::other("capture lock poisoned"))?
                        .outgoing
                        .extend_from_slice(&bytes[..written]);
                }
                Poll::Ready(Ok(written))
            }
            result => result,
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn retains_wire_bytes_without_the_bootstrap_credential() -> io::Result<()> {
        tokio::runtime::Builder::new_current_thread()
            .build()?
            .block_on(check_recording())
    }

    async fn check_recording() -> io::Result<()> {
        let (client, mut peer) = tokio::io::duplex(32);
        let capture = WireCapture::default();
        let mut client = CaptureStream::new(client, Some(capture.clone()));
        client.write_all(b"bootstrap").await?;
        let mut bootstrap = [0; 9];
        peer.read_exact(&mut bootstrap).await?;
        assert_eq!(&bootstrap, b"bootstrap");

        peer.write_all(b"admitted").await?;
        let mut admitted = [0; 8];
        client.read_exact(&mut admitted).await?;
        client.write_all(b"command").await?;
        drop(client);
        assert_eq!(
            capture.into_bytes()?,
            (b"admitted".to_vec(), b"command".to_vec())
        );
        Ok(())
    }
}
