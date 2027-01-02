//! The one limit of players on a Channel. What a Channel keeps for each player at once is sized
//! by it or checked against it here, so no other place holds a second number.

pub use oteryn_gameplay_dispatch_core::gameplay_transport::player_limit::ChannelPlayerLimit;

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
