use oteryn_gameplay_durability::durability::with_holder_trace;
use std::future::Future;

struct ConnectionTraceContext {
    trace: [u8; 16],
    enabled: std::cell::Cell<bool>,
}

tokio::task_local! {
    static CONNECTION_TRACE: ConnectionTraceContext;
}

pub async fn with_connection_trace<F: Future>(trace: [u8; 16], future: F) -> F::Output {
    with_connection_trace_state(trace, false, future).await
}

pub async fn with_selected_connection_trace<F: Future>(trace: [u8; 16], future: F) -> F::Output {
    with_connection_trace_state(trace, true, future).await
}

async fn with_connection_trace_state<F: Future>(
    trace: [u8; 16],
    enabled: bool,
    future: F,
) -> F::Output {
    CONNECTION_TRACE
        .scope(
            ConnectionTraceContext {
                trace,
                enabled: std::cell::Cell::new(enabled),
            },
            // LOGDBG-C: the durable passes this connection issues carry its trace.
            with_holder_trace(trace, future),
        )
        .await
}

pub(crate) fn connection_trace() -> Option<[u8; 16]> {
    CONNECTION_TRACE
        .try_with(|context| context.enabled.get().then_some(context.trace))
        .ok()
        .flatten()
}

pub fn diagnostic_connection_trace() -> Option<[u8; 16]> {
    CONNECTION_TRACE.try_with(|context| context.trace).ok()
}

pub(crate) fn enable_connection_trace() {
    let _ = CONNECTION_TRACE.try_with(|context| context.enabled.set(true));
}
