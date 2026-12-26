//! Core part of `gameplay_transport::quest_callbacks::annihilator`, moved unchanged from `oteryn-gameplay-dispatch`.

// Tibia Fandom's The Annihilator Quest/Spoiler specifies ten minutes and the
// reward room. The native map's clear tile two squares east of its arena door
// provides a shared landing. Crystal's daily lever stays spent.
pub(super) const TRANSFER_AFTER_US: u64 = 600_000_000;
