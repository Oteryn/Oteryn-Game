//! Core part of `gameplay_transport::echo_warden::rewards`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::combat::CapturedRewardPrincipal;

#[derive(Debug, Clone)]
pub struct EchoDeathReward {
    pub stars: u8,
    pub recipients: Vec<CapturedRewardPrincipal>,
}
