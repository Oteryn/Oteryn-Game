//! Core part of `gameplay_transport::rotten_blood_callbacks::advanced::massive`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::creature_source_items::RottenPortalCallback;

pub const MAX_PENDING: usize = 16;

#[derive(Debug, Clone)]
pub enum Stage {
    Attack,
    Respawn {
        source: Arc<RottenBloodSpawnSource>,
        parent: ExactActorRef,
        count: u8,
        next: u8,
    },
}

#[derive(Debug, Clone)]
pub struct Pending {
    pub callback: Arc<RottenPortalCallback>,
    pub centre: RoomPosition,
    pub key: &'static str,
    pub due_us: u64,
    pub phase: u8,
    pub stage: Stage,
}

pub fn set_paused(advanced: &mut AdvancedCallbacks, centre: RoomPosition, paused: bool) {
    if paused {
        if !advanced.paused_centres.contains(&centre) {
            advanced.paused_centres.push(centre);
        }
    } else {
        advanced.paused_centres.retain(|current| *current != centre);
    }
    for boss in &mut advanced.bosses {
        if center(&boss.key) == centre {
            boss.paused = paused;
        }
    }
}
