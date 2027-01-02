//! Core part of `gameplay_transport::quest_kill_objectives`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::quest_state::kill_objectives::NativeObjectiveDeath;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::kill_reward::PendingKillSettlement;
use oteryn_gameplay_quests::quest::death_objectives;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub character: [u8; 16],
    pub lease: u64,
    pub revision: u64,
    pub phases: std::collections::BTreeMap<String, i64>,
    pub grave_objectives: Vec<&'static str>,
}

#[derive(Debug, Clone)]
pub struct CapturedObjective {
    pub snapshot: Snapshot,
    pub transition: &'static str,
    pub source: NativeObjectiveDeath,
}

#[derive(Debug, Default)]
pub struct ObjectiveCaptureCache {
    pub sessions: Vec<Snapshot>,
    pub deaths: Vec<(ExactActorRef, [u8; 16], Arc<Vec<CapturedObjective>>)>,
}

pub fn has_grave_boss_credit(entry: &PendingKillSettlement) -> bool {
    entry.objectives.as_ref().is_some_and(|items| {
        items
            .iter()
            .any(|item| death_objectives::is_grave_boss(item.transition))
    })
}
