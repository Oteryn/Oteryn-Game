//! Core part of `gameplay_transport::container_view`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod browse_cache;

use super::item_view::{ItemKey, ViewItem};
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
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

/// What the Channel owner observes for a container a view command or `USE` names, with reach
/// already decided against the actor's position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContainerObservation {
    /// The item is gone or no longer visible to this session.
    Gone,
    /// A visible item that is not a container, or a corpse (domain 11).
    NotAContainer,
    /// A container out of reach.
    TooFar,
    /// A container in reach: its parent, its entry count and its direct entries in display order.
    Container {
        carried: bool,
        parent: Option<ItemKey>,
        capacity: u8,
        entries: Vec<ViewItem>,
    },
    /// The complete eligible tile stack, before page and handle limits are applied.
    BrowseField {
        position: WorldTilePosition,
        entries: Vec<ViewItem>,
        /// Keeps the Channel's weak tile cache alive only while a viewer holds it.
        lease: Option<browse_cache::BrowseLease>,
    },
}
