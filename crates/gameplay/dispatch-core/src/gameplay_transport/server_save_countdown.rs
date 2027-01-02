//! Core part of `gameplay_transport::server_save_countdown`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_protocol_oteryn::server_save_countdown::ServerSaveCountdown;

/// One countdown minute of one planned reset. `reset_at_unix_ms` keeps the receipt apart
/// from a later day's countdown that ends the same epoch (a skipped reset).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DueServerSaveCountdown {
    /// The planned reset instant this minute counts down to.
    pub reset_at_unix_ms: i64,
    /// The wire notice.
    pub notice: ServerSaveCountdown,
}

impl DueServerSaveCountdown {
    /// Whether a session whose last notice was `sent` takes this one: a new reset, or a
    /// strictly smaller minute of the same one. A clock step back never repeats a minute.
    pub fn follows(&self, sent: Option<(i64, u8)>) -> bool {
        sent.is_none_or(|(reset_at, minutes)| {
            reset_at != self.reset_at_unix_ms || self.notice.minutes_remaining < minutes
        })
    }

    /// The (planned reset instant, minute) a session keeps after sending this notice.
    pub fn receipt(&self) -> (i64, u8) {
        (self.reset_at_unix_ms, self.notice.minutes_remaining)
    }
}

/// The Channel's currently due notice. A leaf lock, never held across an await.
#[derive(Default)]
pub struct ServerSaveCountdownHub {
    pub due: std::sync::Mutex<Option<DueServerSaveCountdown>>,
}

impl ServerSaveCountdownHub {
    pub fn current(&self) -> Option<DueServerSaveCountdown> {
        *self
            .due
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn publish(&self, due: Option<DueServerSaveCountdown>) {
        *self
            .due
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = due;
    }
}
