//! Core part of `gameplay_transport::npc_command::world_contributions`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::durability::consume_transform::CakeBakerContext;
use crate::durability::consume_transform::ConsumeTransformRequest;
use crate::durability::consume_transform::WorldContributionContext;

#[derive(Clone)]
pub struct Pending {
    pub character: crate::domain::CharacterId,
    pub request: ConsumeTransformRequest,
    pub intent: NpcTalkIntent,
    pub context: (u64, u64, String),
    pub delivery: Delivery,
}

#[derive(Clone)]
pub enum Delivery {
    Cake(CakeBakerContext),
    World(WorldContributionContext),
}
