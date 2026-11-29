//! Read-only pacing evidence for the disposable G32 node qualification.
use super::{ServeState, operator_event};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::time::Instant;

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
