//! The one limit of players on a Channel. What a Channel keeps for each player at once is sized
//! by it or checked against it here, so no other place holds a second number.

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

const _: () = assert!(ChannelPlayerLimit::DEFAULT.get() <= ChannelPlayerLimit::MAX);
const _: () = assert!(ChannelPlayerLimit::MAX < super::MAX_NODE_CONNECTIONS);

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[test]
    fn x7a_limit_accepts_its_range_only() {
        for players in [1, 256, 257, 500] {
            assert_eq!(
                ChannelPlayerLimit::new(players).map(ChannelPlayerLimit::get),
                Some(players)
            );
        }
        for players in [0, 501, 512, usize::MAX] {
            assert_eq!(ChannelPlayerLimit::new(players), None);
        }
    }

    #[test]
    fn x7a_limit_defaults_to_the_former_constants() {
        assert_eq!(ChannelPlayerLimit::default().get(), 256);
        let states = crate::gameplay_transport::ChannelSpellStates::default();
        assert_eq!(states.player_limit, ChannelPlayerLimit::DEFAULT);
    }

    #[test]
    fn x7a_limit_sizes_the_retained_casts() {
        let limit = ChannelPlayerLimit::new(3).expect("in range");
        let states = crate::gameplay_transport::ChannelSpellStates::for_players(limit);
        assert!(!states.retained_casts_full(2));
        assert!(states.retained_casts_full(3));
        let states = crate::gameplay_transport::ChannelSpellStates::default();
        assert!(!states.retained_casts_full(255));
        assert!(states.retained_casts_full(256));
    }

    #[test]
    fn x7a_limit_needs_an_open_connection_for_every_player() {
        let limit = ChannelPlayerLimit::new(500).expect("in range");
        assert!(limit.fits_listener(250));
        assert!(!limit.fits_listener(249));
    }
}
