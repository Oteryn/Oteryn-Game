//! Opt-in qualification transcript at the production framing boundary.
use std::cell::RefCell;
use std::future::Future;

tokio::task_local! {
    static TRANSCRIPT: RefCell<Option<Vec<u8>>>;
}

pub async fn capture<T>(run: impl Future<Output = T>) -> (T, Option<Vec<u8>>) {
    TRANSCRIPT
        .scope(RefCell::new(Some(Vec::new())), async {
            let result = run.await;
            (result, TRANSCRIPT.with(|buffer| buffer.take()))
        })
        .await
}

pub(crate) fn record(incoming: bool, prefix: &[u8; 4], body: &[u8]) {
    use oteryn_protocol_oteryn::{MessageType, decode_wire_envelope};
    let _ = TRANSCRIPT.try_with(|buffer| {
        let mut buffer = buffer.borrow_mut();
        let Some(bytes) = buffer.as_mut() else { return };
        if bytes.len() + 5 + body.len() > 32 * 1024 * 1024 {
            *buffer = None;
            return;
        }
        // Bootstrap contains the live admission credential. Preserve the epoch
        // boundary without retaining any authentication material.
        if !incoming
            && decode_wire_envelope(body)
                .is_ok_and(|frame| frame.message_type() == MessageType::ClientBootstrap)
        {
            bytes.extend_from_slice(&[2, 0, 0, 0, 0]);
        } else {
            bytes.push(u8::from(incoming));
            bytes.extend_from_slice(prefix);
            bytes.extend_from_slice(body);
        }
    });
}
