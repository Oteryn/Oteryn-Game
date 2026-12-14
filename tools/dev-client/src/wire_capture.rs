//! Optional byte capture for qualification sessions.

use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const MAX_EXCHANGE_BYTES: usize = 256 * 1024;

tokio::task_local! {
    static EXCHANGE: std::cell::RefCell<QualificationExchange>;
}

/// TLS plaintext read and written within one `capture_qualification_exchange` scope.
#[derive(Default)]
pub struct QualificationExchange {
    pub inbound: Vec<u8>,
    pub outbound: Vec<u8>,
}

/// Record one operation after admission on the current task.
pub async fn capture_qualification_exchange<T>(
    operation: impl std::future::Future<Output = T>,
) -> (T, QualificationExchange) {
    EXCHANGE
        .scope(std::cell::RefCell::default(), async {
            let result = operation.await;
            (result, EXCHANGE.with(std::cell::RefCell::take))
        })
        .await
}

fn record_exchange(outgoing: bool, bytes: &[u8]) -> io::Result<()> {
    EXCHANGE
        .try_with(|exchange| {
            let mut exchange = exchange.borrow_mut();
            let buffer = if outgoing {
                &mut exchange.outbound
            } else {
                &mut exchange.inbound
            };
            if bytes.len() > MAX_EXCHANGE_BYTES - buffer.len() {
                return Err(io::Error::other(
                    "qualification capture exceeded its byte limit",
                ));
            }
            buffer.extend_from_slice(bytes);
            Ok(())
        })
        .unwrap_or(Ok(()))
}

#[derive(Clone, Default, Debug)]
pub struct WireCapture(Arc<Mutex<Bytes>>);

#[derive(Default)]
struct Bytes {
    server: Vec<u8>,
    client: Vec<u8>,
    bootstrap_removed: bool,
}

/// Bytes drained from a capture whose transport is still open.
#[derive(Default)]
pub struct WireBytes {
    pub server: Vec<u8>,
    pub client: Vec<u8>,
}

// The same rule as `Bytes`: never print captured bytes.
impl std::fmt::Debug for WireBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WireBytes")
            .field("server_len", &self.server.len())
            .field("client_len", &self.client.len())
            .finish()
    }
}

// A capture may retain the bootstrap in memory. Never print its bytes.
impl std::fmt::Debug for Bytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bytes")
            .field("server_len", &self.server.len())
            .field("client_len", &self.client.len())
            .finish()
    }
}

impl WireCapture {
    /// Server bytes captured so far.
    pub fn inbound_len(&self) -> io::Result<usize> {
        Ok(self
            .0
            .lock()
            .map_err(|_| io::Error::other("capture lock poisoned"))?
            .server
            .len())
    }

    /// Drain the bytes captured so far while the transport stays open. The first drain drops
    /// the bootstrap frame from the client stream, so admission material never leaves it.
    pub async fn take(&self) -> Result<WireBytes, oteryn_session::SessionError> {
        let (server, client, strip_bootstrap) = {
            let mut bytes = self
                .0
                .lock()
                .map_err(|_| io::Error::other("capture lock poisoned"))?;
            let strip = !std::mem::replace(&mut bytes.bootstrap_removed, true);
            (
                std::mem::take(&mut bytes.server),
                std::mem::take(&mut bytes.client),
                strip,
            )
        };
        let client = if strip_bootstrap {
            let mut commands = client.as_slice();
            oteryn_session::read_frame(&mut commands).await?;
            commands.to_vec()
        } else {
            client
        };
        Ok(WireBytes { server, client })
    }

    /// Return the unmodified server stream and post-bootstrap client stream.
    pub async fn finish(self) -> Result<(Vec<u8>, Vec<u8>), oteryn_session::SessionError> {
        let bytes = Arc::try_unwrap(self.0)
            .map_err(|_| io::Error::other("capture transport still open"))?
            .into_inner()
            .map_err(|_| io::Error::other("capture lock poisoned"))?;
        let mut commands = bytes.client.as_slice();
        oteryn_session::read_frame(&mut commands).await?;
        if bytes.server.is_empty() || commands.is_empty() {
            return Err(io::Error::other("empty capture").into());
        }
        Ok((bytes.server, commands.to_vec()))
    }
}

#[derive(Debug)]
pub struct RecordingStream {
    pub(super) inner: oteryn_session_tcp::TcpTlsStream,
    pub(super) capture: Option<WireCapture>,
}

impl AsyncRead for RecordingStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.inner).poll_read(cx, buf);
        if matches!(result, Poll::Ready(Ok(()))) {
            record_exchange(false, &buf.filled()[before..])?;
        }
        if matches!(result, Poll::Ready(Ok(())))
            && let Some(capture) = &self.capture
        {
            capture
                .0
                .lock()
                .map_err(|_| io::Error::other("capture lock poisoned"))?
                .server
                .extend_from_slice(&buf.filled()[before..]);
        }
        result
    }
}

impl AsyncWrite for RecordingStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(size)) = result {
            record_exchange(true, &buf[..size])?;
        }
        if let Poll::Ready(Ok(size)) = result
            && let Some(capture) = &self.capture
        {
            capture
                .0
                .lock()
                .map_err(|_| io::Error::other("capture lock poisoned"))?
                .client
                .extend_from_slice(&buf[..size]);
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
