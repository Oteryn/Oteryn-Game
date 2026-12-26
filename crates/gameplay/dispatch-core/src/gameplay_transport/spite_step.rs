//! Core part of `gameplay_transport::spite_step`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod megalomania;
pub mod weeping;

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::soul_war_source::step::PreparedSpiteStep;
use crate::durability::quest_state::soul_war_source::step::SoulWarSourceStep;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::SourceActorReservation;
use crate::foundation::SourceActorReservationProof;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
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

impl AdmissionOwners<'_, '_, '_> {
    pub async fn drain_spite_recovery_notices(&self) {
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if runtime.owner_fence().is_err() {
            return;
        }
        let now = self.owner_now().get();
        states.spite_steps.recovery.retain(|(actor, session, due)| {
            if runtime.player_control_facts(*actor, *session).is_err() {
                return false;
            }
            if *due > now {
                return true;
            }
            self.states.server_messages.send_current(
                *session,
                ServerMessage::Advance("Your soul has recovered!".into()),
            );
            false
        });
    }
}
