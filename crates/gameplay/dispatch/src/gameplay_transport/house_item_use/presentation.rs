//! The tests of the House cue publication that `oteryn-gameplay-dispatch-house` owns.
use super::super::actor_spell::ChannelSpellStates;
use super::super::chat_intent::ChatRuntime;
use crate::durability::house_scope_handoff::HouseId;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use oteryn_gameplay_dispatch_house::gameplay_transport::house_item_use::presentation::{
    Publication, publish,
};
use tokio::sync::Mutex;

#[path = "presentation_tests.rs"]
mod tests;
