//! Bounded source timers share the Channel source-owner loop and native carrier.

pub mod shared_trial;

pub const MAX_TIMED_ENCOUNTERS: usize = 64;
