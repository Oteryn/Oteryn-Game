//! Core part of `gameplay_transport::npc_command::seasonal`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::durability::reward_claim_mint::SantaPresentRequest;

#[derive(Clone)]
pub struct Pending {
    pub character: crate::domain::CharacterId,
    pub request: SantaPresentRequest,
    pub intent: NpcTalkIntent,
    pub context: (u64, u64, String),
}
