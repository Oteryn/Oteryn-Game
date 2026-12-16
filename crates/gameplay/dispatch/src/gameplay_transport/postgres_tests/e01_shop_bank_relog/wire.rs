//! Record only server-to-client bytes. The inbound bootstrap carries an admission grant.
use super::TestResult;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};

pub(super) struct Server {
    stream: DuplexStream,
    pub(super) bytes: Vec<u8>,
}

impl Server {
    pub(super) fn new(stream: DuplexStream) -> Self {
        Self {
            stream,
            bytes: Vec::new(),
        }
    }
}

impl AsyncRead for Server {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Server {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, bytes);
        if let Poll::Ready(Ok(written)) = result {
            self.bytes.extend_from_slice(&bytes[..written]);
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

pub(super) fn publish(original: &[u8], relog: &[u8], oracle: &serde_json::Value) -> TestResult {
    if let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let dir = std::path::Path::new(&root).join("e01");
        std::fs::create_dir(&dir)?;
        std::fs::write(dir.join("original.wire"), original)?;
        std::fs::write(dir.join("relog.wire"), relog)?;
        std::fs::write(dir.join("server-oracle.json"), serde_json::to_vec(oracle)?)?;
    }
    Ok(())
}
