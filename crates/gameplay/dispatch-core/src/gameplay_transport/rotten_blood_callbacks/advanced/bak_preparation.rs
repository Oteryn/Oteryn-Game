//! Core part of `gameplay_transport::rotten_blood_callbacks::advanced::bak_preparation`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::quest_state::rotten_flame::BakFirstThinkClaim;
use crate::durability::quest_state::rotten_flame::phase::BakPhasePublication;

#[derive(Debug)]
pub struct Pending {
    pub claim: Arc<BakFirstThinkClaim>,
    pub occurrence: ThinkOccurrence,
    pub started_us: u64,
    pub resolved: bool,
    pub sources: Sources,
    pub publication: Option<Arc<BakPhasePublication>>,
}

#[derive(Debug, Clone)]
pub struct Sources {
    pub spawn: Arc<RottenBloodSpawnSource>,
    pub portal: Arc<crate::durability::creature_source_items::RottenPortalSource>,
    pub icon: Arc<RottenBloodIconSource>,
}
