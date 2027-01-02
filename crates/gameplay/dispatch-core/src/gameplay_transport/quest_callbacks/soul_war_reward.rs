//! Core part of `gameplay_transport::quest_callbacks::soul_war_reward`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::reward_claim_mint::RewardClaimMintRequest;

#[derive(Clone)]
pub struct Pending {
    pub character: crate::domain::CharacterId,
    pub request: RewardClaimMintRequest,
}
