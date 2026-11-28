//! Presentation for the server-selected utterance on a committed USE receipt.
use crate::world_interaction::{menu::State, protocol::world_object::PotionUtterance};
use std::time::Instant;

pub fn apply_utterance(state: &mut State, utterance: PotionUtterance, now: Instant) {
    state.set_feedback(utterance.text().into(), now);
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
