//! Core part of `gameplay_transport::loop_move::from_memory`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod loot;
pub mod quick_loot;

use super::super::channel_journal::ChannelJournal;
use super::super::item_use::from_memory::SAVED_BEFORE_COMMAND;
use super::*;
use tokio::time::Instant;
