//! Bounded frame recording for live qualification and offline replay.
use std::sync::{Arc, Mutex};

const MAX_CAPTURE_BYTES: usize = 16 * 1024 * 1024;

tokio::task_local! {
    static ACTIVE: WireCapture;
}

#[derive(Default)]
struct Frames {
    server: Vec<u8>,
    commands: Vec<u8>,
    saw_bootstrap: bool,
    overflowed: bool,
}

/// Records complete frame bytes observed by the session on one task.
#[derive(Clone, Default)]
pub struct WireCapture(Arc<Mutex<Frames>>);

impl WireCapture {
    /// Records frames while polling this operation on the calling task.
    pub async fn record<F: std::future::Future>(&self, operation: F) -> F::Output {
        ACTIVE.scope(self.clone(), operation).await
    }

    /// Extracts the server stream and the client stream with its grant-bearing bootstrap omitted.
    pub fn finish(self) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
        let frames = Arc::try_unwrap(self.0)
            .map_err(|_| std::io::Error::other("wire capture is still shared"))?
            .into_inner()
            .map_err(|_| std::io::Error::other("wire capture was poisoned"))?;
        if frames.overflowed
            || !frames.saw_bootstrap
            || frames.server.is_empty()
            || frames.commands.is_empty()
        {
            return Err(std::io::Error::other(
                "wire capture is incomplete or oversized",
            ));
        }
        Ok((frames.server, frames.commands))
    }
}

pub(super) fn frame(outbound: bool, prefix: [u8; 4], body: &[u8]) {
    let _ = ACTIVE.try_with(|capture| {
        let Ok(mut frames) = capture.0.lock() else {
            return;
        };
        if outbound && !frames.saw_bootstrap {
            frames.saw_bootstrap = true;
            if !crate::decode_wire_envelope(body).is_ok_and(|envelope| {
                envelope.message_type() == crate::MessageType::ClientBootstrap
            }) {
                frames.overflowed = true;
            }
            return;
        }
        if frames.overflowed
            || frames.commands.len() + frames.server.len() + body.len() + prefix.len()
                > MAX_CAPTURE_BYTES
        {
            frames.overflowed = true;
            return;
        }
        let buffer = if outbound {
            &mut frames.commands
        } else {
            &mut frames.server
        };
        buffer.extend_from_slice(&prefix);
        buffer.extend_from_slice(body);
    });
}
