//! Capture only the ordered plaintext traffic consumed by the real client after its bootstrap
//! write. The admission grant is never retained. Each record is a direction byte, a big-endian
//! u32 byte count, and the bytes actually read or written.
#[path = "../../qualification/e2e_all/e04_trade.rs"]
mod journey;
pub use journey::*;

use super::*;
use std::{
    path::Path,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub const MAX_CAPTURE_BYTES: usize = 16 << 20;
pub type RecordedClient = Session<Recording<oteryn_session_tcp::TcpTlsStream>>;

#[derive(Default, Clone)]
pub struct Transcript(Arc<Mutex<Vec<u8>>>);

impl Transcript {
    fn record(&self, direction: u8, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let mut data = self
            .0
            .lock()
            .map_err(|_| io::Error::other("E04 transcript lock poisoned"))?;
        if data.len().saturating_add(5).saturating_add(bytes.len()) > MAX_CAPTURE_BYTES {
            return Err(io::Error::other("E04 transcript exceeds the capture bound"));
        }
        data.push(direction);
        data.extend(
            u32::try_from(bytes.len())
                .map_err(io::Error::other)?
                .to_be_bytes(),
        );
        data.extend(bytes);
        Ok(())
    }

    pub fn write(&self, path: &Path) -> io::Result<()> {
        let data = self
            .0
            .lock()
            .map_err(|_| io::Error::other("E04 transcript lock poisoned"))?;
        if data.is_empty() {
            return Err(io::Error::other("E04 transcript is empty"));
        }
        std::fs::write(path, &*data)
    }
}

pub struct Recording<S> {
    inner: S,
    transcript: Transcript,
    reading_started: bool,
}

impl<S> Recording<S> {
    pub fn new(inner: S, transcript: Transcript) -> Self {
        Self {
            inner,
            transcript,
            reading_started: false,
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Recording<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.reading_started = true;
        let from = buf.filled().len();
        std::task::ready!(Pin::new(&mut self.inner).poll_read(cx, buf))?;
        Poll::Ready(self.transcript.record(b'R', &buf.filled()[from..]))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Recording<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let written = std::task::ready!(Pin::new(&mut self.inner).poll_write(cx, bytes))?;
        if self.reading_started {
            self.transcript.record(b'W', &bytes[..written])?;
        }
        Poll::Ready(Ok(written))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

pub async fn connect(
    request: JoinRequest<'_>,
    transcript: Transcript,
) -> std::result::Result<RecordedClient, DevClientError> {
    let stream = oteryn_session_tcp::connect(TcpConnect {
        address: request.address,
        server_name: request.server_name,
        root_certificate: request.root_certificate,
        deadline: request.deadline,
    })
    .await?;
    Ok(Session::admit(
        Recording::new(stream, transcript),
        Admission {
            appearance_items: None,
            schema_revision: request.schema_revision,
            character_id: request.character_id,
            admission_material: request.admission_material,
            client_build_id: request.client_build_id,
            supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
            deadline: request.deadline,
        },
    )
    .await?)
}

/// Metadata comes from the pinned content index and a starter recipe before the first command.
/// Only the .wire files contain observations.
pub fn write_capture(
    folder: &Path,
    items: [u32; 2],
    before: &[Inventory; 2],
    transcripts: &[Transcript; 4],
) -> Result {
    use std::fmt::Write as _;
    let mut oracle = format!("{} {}\n", items[0], items[1]);
    for bag in before {
        for [slot, definition, quantity, subtype] in bag {
            write!(oracle, "{slot} {definition} {quantity} {subtype};")?;
        }
        oracle.push('\n');
    }
    for (number, transcript) in transcripts.iter().enumerate() {
        transcript.write(&folder.join(format!("e04-{number}.wire")))?;
    }
    std::fs::write(folder.join("e04-oracle.txt"), oracle)?;
    Ok(())
}
