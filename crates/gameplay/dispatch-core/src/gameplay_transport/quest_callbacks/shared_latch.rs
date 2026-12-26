//! Core part of `gameplay_transport::quest_callbacks::shared_latch`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

pub struct LatchRun {
    pub switches: Vec<(Callback, u64, u64)>,
    pub participants: Vec<(ExactActorRef, GameSessionId)>,
    pub warning: Option<u64>,
}
