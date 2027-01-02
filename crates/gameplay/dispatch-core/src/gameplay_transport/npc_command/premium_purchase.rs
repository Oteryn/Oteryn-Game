//! Core part of `gameplay_transport::npc_command::premium_purchase`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::content::npc_catalogue::premium_services::PremiumNpcService;
use crate::durability::npc_purchase::QuestBlessingOffer;

#[derive(Clone)]
pub struct PendingPurchase {
    pub service: PremiumNpcService,
    pub quest_stage: Option<QuestBlessingOffer>,
    pub context: (u64, u64, String),
    pub npc: EntityRef,
    pub fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    pub opened: u64,
    pub node: ([u8; 16], u64),
}
