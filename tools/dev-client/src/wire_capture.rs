//! Opt-in capture of the decoded TLS stream for qualification replay.
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use super::TcpTlsStream;

#[derive(Clone, Default)]
pub struct WireCapture(Arc<Mutex<CapturedWire>>);

#[derive(Default)]
pub struct CapturedWire {
    pub server: Vec<u8>,
    pub commands: Vec<u8>,
    bootstrap_bytes_left: Option<usize>,
    bootstrap_header: Vec<u8>,
}

impl WireCapture {
    /// Record one connection. The original ClientBootstrap is omitted from the capture.
    pub async fn record<T>(&self, connect: impl Future<Output = T>) -> T {
        ACTIVE.scope(self.clone(), connect).await
    }

    pub fn finish(self) -> io::Result<CapturedWire> {
        let mutex =
            Arc::into_inner(self.0).ok_or_else(|| io::Error::other("capture still active"))?;
        let data = mutex
            .into_inner()
            .map_err(|_| io::Error::other("capture poisoned"))?;
        if data.bootstrap_bytes_left != Some(0)
            || data.server.is_empty()
            || data.commands.is_empty()
        {
            return Err(io::Error::other("incomplete wire capture"));
        }
        Ok(data)
    }
}

tokio::task_local! {
    static ACTIVE: WireCapture;
}

pub struct DevTransport {
    tls: TcpTlsStream,
    capture: Option<WireCapture>,
}

impl std::fmt::Debug for DevTransport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DevTransport")
            .finish_non_exhaustive()
    }
}

impl DevTransport {
    pub(super) fn new(tls: TcpTlsStream) -> Self {
        Self {
            tls,
            capture: ACTIVE.try_with(Clone::clone).ok(),
        }
    }
}

impl AsyncRead for DevTransport {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let start = buf.filled().len();
        let result = Pin::new(&mut self.tls).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = result
            && let Some(capture) = &self.capture
        {
            let mut data = capture
                .0
                .lock()
                .map_err(|_| io::Error::other("capture poisoned"))?;
            data.server.extend_from_slice(&buf.filled()[start..]);
        }
        result
    }
}

impl AsyncWrite for DevTransport {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.tls).poll_write(cx, bytes);
        if let Poll::Ready(Ok(written)) = result
            && let Some(capture) = &self.capture
        {
            let mut data = capture
                .0
                .lock()
                .map_err(|_| io::Error::other("capture poisoned"))?;
            let mut bytes = &bytes[..written];
            if data.bootstrap_bytes_left.is_none() {
                // `write_frame` prefixes each frame with a network-order length.
                let take = (4 - data.bootstrap_header.len()).min(bytes.len());
                data.bootstrap_header.extend_from_slice(&bytes[..take]);
                bytes = &bytes[take..];
                if data.bootstrap_header.len() == 4 {
                    let length =
                        oteryn_protocol_oteryn::FrameLength::from_prefix(&data.bootstrap_header)
                            .map_err(|_| io::Error::other("invalid bootstrap frame length"))?;
                    data.bootstrap_bytes_left = Some(length.get() as usize);
                }
            }
            if let Some(remaining) = &mut data.bootstrap_bytes_left {
                let skip = (*remaining).min(bytes.len());
                *remaining -= skip;
                data.commands.extend_from_slice(&bytes[skip..]);
            }
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tls).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tls).poll_shutdown(cx)
    }
}
