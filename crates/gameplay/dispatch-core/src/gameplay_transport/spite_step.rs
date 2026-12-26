//! Core part of `gameplay_transport::spite_step`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod megalomania;
pub mod weeping;

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::soul_war_source::step::PreparedSpiteStep;
use crate::durability::quest_state::soul_war_source::step::SoulWarSourceStep;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::SourceActorReservation;
use std::sync::Arc;

#[derive(Debug, Default)]
pub struct SpiteStepState {
    pub creatures: Arc<crate::movement::monster_map::SourceCreatureStepQueue>,
    pub pending: Vec<PendingStep>,
    pub completed: Vec<(ExactActorRef, GameSessionId, u64)>,
    pub recovery: Vec<(ExactActorRef, GameSessionId, u64)>,
}

#[derive(Debug, Clone)]
pub struct PendingStep {
    pub movement: PreparedSpiteStep,
    pub reservation: SourceActorReservation,
    pub selected: Option<(SoulWarSourceStep, CurrentCharacterGameplayFence)>,
    pub completed_items: Vec<[u8; 16]>,
    pub fire_finished: bool,
    pub quest_finished: bool,
    pub weeping: Option<weeping::PendingWeeping>,
    pub megalomania: Option<megalomania::PendingMegalomania>,
}

impl SpiteStepState {
    pub fn next_due_us(&self) -> Option<u64> {
        self.recovery.iter().map(|(_, _, due)| *due).min()
    }
}
