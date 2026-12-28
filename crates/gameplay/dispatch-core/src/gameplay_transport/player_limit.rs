//! Core part of `gameplay_transport::player_limit`, moved unchanged from `oteryn-gameplay-dispatch`.

/// How many players may play on the Channel at once. A player in the time to reconnect counts.
///
/// The notice recipients and the retained casts take this number. The listener's open
/// connections are checked against it at boot, and only when the number was configured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelPlayerLimit(usize);

impl ChannelPlayerLimit {
    /// The number of a Channel whose configuration does not name one.
    pub const DEFAULT: Self = Self(super::MAX_CONNECTIONS);
    /// The highest number that every fixed bound of a Channel leaves room for: the sessions with
    /// a tracked position and the player slots that the spawns leave free. It stays below
    /// `NET03-NODE-CONNECTIONS`.
    pub const MAX: usize = super::last_position::MAX_TRACKED_SESSIONS;

    #[must_use]
    pub const fn new(players: usize) -> Option<Self> {
        if players >= 1 && players <= Self::MAX {
            Some(Self(players))
        } else {
            None
        }
    }

    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }

    /// Whether every player may hold a connection at the same time, with `entering` connections
    /// before admission as the listener's budget.
    #[must_use]
    pub const fn fits_listener(self, entering: usize) -> bool {
        self.0 <= super::ListenerLimits::open_for(entering)
    }
}

impl Default for ChannelPlayerLimit {
    fn default() -> Self {
        Self::DEFAULT
    }
}
