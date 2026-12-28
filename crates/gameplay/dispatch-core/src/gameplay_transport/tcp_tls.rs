//! Core part of `gameplay_transport::tcp_tls`, moved unchanged from `oteryn-gameplay-dispatch`.

use std::io;

/// Frame I/O errors survive the serve paths that translate them into a generic disconnect.
/// The listener polls each connection under its own scope.
#[derive(Clone, Copy)]
pub struct FrameFailure {
    pub stage: &'static str,
    pub kind: io::ErrorKind,
}

pub fn record_failure(stage: &'static str, error: &io::Error) {
    super::listener::record_transport_failure(FrameFailure {
        stage,
        kind: error.kind(),
    });
}

pub fn record_protocol_failure(error: &crate::foundation::FoundationProtocolError) {
    use crate::foundation::FoundationProtocolError::{MalformedEnvelope, MalformedFrame};
    let stage = match error {
        MalformedEnvelope => "envelope",
        MalformedFrame => "frame_length",
        _ => "protocol",
    };
    record_failure(stage, &io::ErrorKind::InvalidData.into());
}
