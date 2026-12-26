//! Core part of `gameplay_transport::container_view`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod browse_cache;

use tokio::time::Duration;
use tokio::time::Instant;

/// `BAGS0-RL-04`: view commands per [`VIEW_COMMAND_WINDOW`].
pub const MAX_VIEW_COMMANDS_PER_WINDOW: usize = 10;

pub const VIEW_COMMAND_WINDOW: Duration = Duration::from_secs(1);

/// `BAGS0-RL-04`: the instants of one GameSession's view commands still inside the sliding
/// window. It is carried in [`super::item_view::ItemViewContinuity`], so a reconnect, resume or
/// transfer keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewCommandWindow(pub [Option<Instant>; MAX_VIEW_COMMANDS_PER_WINDOW]);

impl ViewCommandWindow {
    pub const EMPTY: Self = Self([None; MAX_VIEW_COMMANDS_PER_WINDOW]);

    /// Whether one more view command fits the sliding window ending at `now`; if so it is
    /// recorded in a place that is free or has left the window.
    pub fn admit(&mut self, now: Instant) -> bool {
        let free = self.0.iter_mut().find(|slot| {
            !matches!(slot, Some(at) if now.saturating_duration_since(*at) < VIEW_COMMAND_WINDOW)
        });
        let Some(slot) = free else {
            return false;
        };
        *slot = Some(now);
        true
    }
}

impl Default for ViewCommandWindow {
    fn default() -> Self {
        Self::EMPTY
    }
}
