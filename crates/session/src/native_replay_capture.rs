//! Qualification-only recording of the original native envelopes at the session boundary.
use std::cell::RefCell;
use std::future::Future;

const MAX_CAPTURE_BYTES: usize = 64 * 1024 * 1024;

tokio::task_local! {
    static EXCHANGE: RefCell<Option<Vec<u8>>>;
}

/// Record one task's native exchange. The one-time client admission grant is omitted.
/// A capture that exceeds the bound is discarded and must fail qualification.
pub async fn record_native_exchange<T>(task: impl Future<Output = T>) -> (T, Option<Vec<u8>>) {
    EXCHANGE
        .scope(RefCell::new(Some(Vec::new())), async {
            let result = task.await;
            (
                result,
                EXCHANGE.with(|exchange| exchange.borrow_mut().take()),
            )
        })
        .await
}

pub(super) fn record(inbound: bool, prefix: [u8; 4], body: &[u8]) {
    let _ = EXCHANGE.try_with(|exchange| {
        if !inbound
            && oteryn_protocol_oteryn::decode_wire_envelope(body).is_ok_and(|frame| {
                frame.message_type() == oteryn_protocol_oteryn::MessageType::ClientBootstrap
            })
        {
            return;
        }
        let mut exchange = exchange.borrow_mut();
        let Some(bytes) = exchange.as_mut() else {
            return;
        };
        if bytes.len().saturating_add(5).saturating_add(body.len()) > MAX_CAPTURE_BYTES {
            *exchange = None;
            return;
        }
        bytes.push(u8::from(inbound));
        bytes.extend_from_slice(&prefix);
        bytes.extend_from_slice(body);
    });
}
