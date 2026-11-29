use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// Exact application bytes read and written by the dev client's Session.
#[derive(Clone, Debug, Default)]
pub struct WireCapture(Arc<Mutex<Transcript>>);

#[derive(Debug, Default)]
struct Transcript {
    server: Vec<u8>,
    client: Vec<u8>,
    reads: Vec<(usize, usize)>,
}

impl WireCapture {
    /// Borrow the server and client transcripts, in that order.
    pub fn inspect<T>(
        &self,
        read: impl FnOnce(&[u8], &[u8], &[(usize, usize)]) -> T,
    ) -> io::Result<T> {
        let capture = self
            .0
            .lock()
            .map_err(|_| io::Error::other("wire capture lock poisoned"))?;
        Ok(read(&capture.server, &capture.client, &capture.reads))
    }
}

#[derive(Debug)]
pub struct CapturedStream<S>(pub(crate) S, pub(crate) Option<WireCapture>);

impl<S: AsyncRead + Unpin> AsyncRead for CapturedStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let start = buffer.filled().len();
        std::task::ready!(Pin::new(&mut this.0).poll_read(cx, buffer))?;
        if let Some(capture) = &this.1
            && buffer.filled().len() > start
        {
            let mut trace = capture
                .0
                .lock()
                .map_err(|_| io::Error::other("wire capture lock poisoned"))?;
            trace.server.extend_from_slice(&buffer.filled()[start..]);
            let read = (trace.server.len(), trace.client.len());
            trace.reads.push(read);
        }
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for CapturedStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let count = std::task::ready!(Pin::new(&mut this.0).poll_write(cx, bytes))?;
        if let Some(capture) = &this.1 {
            capture
                .0
                .lock()
                .map_err(|_| io::Error::other("wire capture lock poisoned"))?
                .client
                .extend_from_slice(&bytes[..count]);
        }
        Poll::Ready(Ok(count))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().0).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().0).poll_shutdown(cx)
    }
}
