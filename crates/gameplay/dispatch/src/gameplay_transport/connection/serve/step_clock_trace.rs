//! Read-only timing evidence for disposable node qualification.
use super::{ServeState, operator_event};
use std::cell::Cell;
use std::future::Future;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::time::Instant;

tokio::task_local! {
    static LOGOUT_RELEASE: Cell<Option<Instant>>;
}

fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var_os("OTERYN_QUALIFICATION_CLOCK_FILE").is_some()
            && std::env::var_os("OTERYN_QUALIFICATION_STEP_TRACE").as_deref()
                == Some(std::ffi::OsStr::new("1"))
    })
}

fn timestamp(at: Instant) -> i128 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    let origin = *ORIGIN.get_or_init(|| at);
    if at >= origin {
        at.duration_since(origin).as_nanos() as i128
    } else {
        -(origin.duration_since(at).as_nanos() as i128)
    }
}

fn deadline(at: Option<Instant>) -> String {
    at.map_or_else(|| "none".into(), |at| timestamp(at).to_string())
}

pub(super) fn moved(session: &ServeState, command_id: u64, at: Instant, duration: Duration) {
    if enabled() {
        let id = crate::gameplay_transport::format_connection_trace(
            *session.admitted.game_session_id.as_bytes(),
        );
        operator_event(&format!(
            "event=qualification_step_moved session={id} command_id={command_id} committed_ns={} duration_ns={} deadline_ns={}",
            timestamp(at),
            duration.as_nanos(),
            deadline(session.pacer.next_due()),
        ));
    }
}

pub(super) fn refused(
    session: &ServeState,
    command_id: u64,
    received_at: Instant,
    previous_deadline: Option<Instant>,
) {
    if enabled() {
        let id = crate::gameplay_transport::format_connection_trace(
            *session.admitted.game_session_id.as_bytes(),
        );
        operator_event(&format!(
            "event=qualification_step_refused session={id} command_id={command_id} received_ns={} before_ns={} after_ns={}",
            timestamp(received_at),
            deadline(previous_deadline),
            deadline(session.pacer.next_due()),
        ));
    }
}

/// Sample the first acknowledgement of the commit or read proving the terminal state.
pub(in crate::gameplay_transport) fn record_logout_release() {
    let _ = LOGOUT_RELEASE.try_with(|release| {
        if release.get().is_none() {
            release.set(Some(Instant::now()));
        }
    });
}

/// The result sequence is assigned after any preceding cooldown frames.
pub(super) fn logout_released(
    admitted: super::AdmittedSession,
    command_id: u64,
    release: Option<Instant>,
    result_server_sequence: u64,
) {
    if let Some(at) = release {
        let id = crate::gameplay_transport::format_connection_trace(
            *admitted.game_session_id.as_bytes(),
        );
        operator_event(&format!(
            "event=qualification_logout_release session={id} command_id={command_id} release_committed_ns={} result_server_sequence={result_server_sequence} result_sampled_ns={}",
            timestamp(at),
            timestamp(Instant::now()),
        ));
    }
}

/// Scope the release observation to this logout authority call, including any activity handoff.
pub(super) async fn observe_logout<T>(logout: impl Future<Output = T>) -> (T, Option<Instant>) {
    let tracing = enabled();
    #[cfg(test)]
    let tracing = tracing || TEST_LOGOUT_TRACE.try_with(|()| ()).is_ok();
    if !tracing {
        return (logout.await, None);
    }
    LOGOUT_RELEASE
        .scope(Cell::new(None), async {
            let reply = logout.await;
            (reply, LOGOUT_RELEASE.with(Cell::get))
        })
        .await
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static TEST_LOGOUT_TRACE: ();
}
