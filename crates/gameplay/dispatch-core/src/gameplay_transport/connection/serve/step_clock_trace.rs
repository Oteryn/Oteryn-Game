//! Core part of `gameplay_transport::connection::serve::step_clock_trace`, moved unchanged from `oteryn-gameplay-dispatch`.

use std::cell::Cell;
use tokio::time::Instant;

tokio::task_local! {
    pub static LOGOUT_RELEASE: Cell<Option<Instant>>;
}

/// Sample the first acknowledgement of the commit or read proving the terminal state.
pub fn record_logout_release() {
    let _ = LOGOUT_RELEASE.try_with(|release| {
        if release.get().is_none() {
            release.set(Some(Instant::now()));
        }
    });
}
