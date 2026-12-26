//! Core part of `gameplay_transport::item_use::soul_war_source`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::item_use::soul_war_source::SoulWarUseTargetRead;
use crate::foundation::SourceActorReservation;
use crate::foundation::SourceActorReservationProof;
use crate::foundation::source_reservation_seal;
use crate::gameplay_transport::soul_war_callbacks::cruelty::maw::PreparedMawUse;
use crate::gameplay_transport::soul_war_callbacks::megalomania::sanity::PreparedSanityUse;

#[derive(Debug, Clone)]
pub struct PreparedSorrowUse {
    pub before: oteryn_gameplay_encounters::bosses::goshnars_hatred::HatredRoom,
    pub after: oteryn_gameplay_encounters::bosses::goshnars_hatred::HatredRoom,
    pub affected: [ExactActorRef; 1],
    pub at: crate::foundation::MovementLocalPosition,
}

#[derive(Debug, Clone)]
pub struct PendingSourceUse {
    pub actor: ExactActorRef,
    pub command: UseCommand,
    pub wire: [u8; 32],
    pub input: crate::durability::quest_state::soul_war_source::SoulWarSourceUse,
    pub maw: Option<PreparedMawUse>,
    pub sanity: Option<PreparedSanityUse>,
    pub sorrow: Option<PreparedSorrowUse>,
    pub reservation: Option<SourceActorReservation>,
    pub phase: SourceUsePhase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceUsePhase {
    Preparing,
    WriteIssued,
    Completed(UseDisposition),
}

impl PendingSourceUse {
    pub fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        let pin = runtime.content_pin();
        let selected = &self.input.target;
        rotten_essence::current(runtime, self.actor, self.command)
            && runtime.binding().runtime_scope() == selected.runtime_scope()
            && runtime.binding().scope_generation() == selected.scope_generation()
            && pin.activation_sequence() == selected.activation_sequence()
            && pin.server_artifact_digest() == selected.server_artifact_digest()
            && pin.client_artifact_digest() == selected.client_artifact_digest()
            && pin.frame_binding_digest() == selected.frame_binding_digest()
            && runtime.map_revision_digest() == selected.map_revision_digest()
    }
}

impl source_reservation_seal::Sealed for PendingSourceUse {}

impl SourceActorReservationProof for PendingSourceUse {
    fn owner(&self) -> (ExactActorRef, GameSessionId) {
        (self.actor, self.command.game_session_id)
    }
    fn event_identity(&self) -> [u8; 16] {
        self.input.item.event_id
    }
    fn source_binding_digest(&self) -> [u8; 32] {
        self.wire
    }
    fn affected_actors(&self) -> &[ExactActorRef] {
        self.maw
            .as_ref()
            .map(PreparedMawUse::affected)
            .or_else(|| self.sanity.as_ref().map(PreparedSanityUse::affected))
            .or_else(|| {
                self.sorrow
                    .as_ref()
                    .map(|prepared| prepared.affected.as_slice())
            })
            .unwrap_or(&[])
    }
    fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.current_for(runtime)
    }
}
