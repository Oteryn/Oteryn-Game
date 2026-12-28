//! Core part of `gameplay_transport::npc_command::coin_exchange`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use oteryn_gameplay_economy::coin_exchange::CoinExchange;

#[derive(Debug, Clone, Copy)]
pub enum Topic {
    PlatinumDestination,
    Amount(CoinExchange),
    Confirm(CoinExchange, u64),
}

#[derive(Clone)]
pub struct Pending {
    pub topic: Topic,
    pub context: (u64, u64, String),
    pub npc: EntityRef,
    pub fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    pub node: ([u8; 16], u64),
    pub opened: u64,
}
