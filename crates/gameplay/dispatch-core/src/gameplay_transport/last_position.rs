//! Core part of `gameplay_transport::last_position`, moved unchanged from `oteryn-gameplay-dispatch`.

/// The most sessions a Channel tracks at once: the 500 player slots its carrier reserves for
/// player admission (`SPAWN_ACTIVATION_PLAYER_HEADROOM`, the D128 target of 500 concurrent
/// players per Channel). Not the listener's connection limit: a track outlives its socket while
/// the actor is held for reconnect, and a freed connection admits another character.
pub const MAX_TRACKED_SESSIONS: usize = 500;
