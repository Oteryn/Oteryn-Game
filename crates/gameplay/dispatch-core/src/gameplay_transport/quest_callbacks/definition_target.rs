//! Core part of `gameplay_transport::quest_callbacks::definition_target`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::quest_world_callback::QuestWorldToolContext;
use crate::foundation::SourceActorReservation;
use crate::foundation::SourceActorReservationProof;
use crate::foundation::source_reservation_seal;

pub struct GroundUseProof {
    pub actor: ExactActorRef,
    pub command: CommandRef,
    pub fence: CurrentCharacterGameplayFence,
    pub at: MovementPositionSnapshot,
    pub binding: [u8; 32],
    pub affected: Vec<ExactActorRef>,
}

impl source_reservation_seal::Sealed for GroundUseProof {}

impl SourceActorReservationProof for GroundUseProof {
    fn owner(&self) -> (ExactActorRef, GameSessionId) {
        (self.actor, self.command.game_session_id())
    }

    fn event_identity(&self) -> [u8; 16] {
        let mut id = [0; 16];
        id[8..].copy_from_slice(&self.command.command_id().get().to_be_bytes());
        id
    }

    fn source_binding_digest(&self) -> [u8; 32] {
        self.binding
    }

    fn affected_actors(&self) -> &[ExactActorRef] {
        &self.affected
    }

    fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.binding().runtime_scope() == self.fence.runtime_scope
            && runtime.binding().scope_generation() == self.fence.scope_ownership_generation
            && runtime
                .bound_attacker_lease(self.actor, self.command.game_session_id())
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == self.fence.character_id.as_bytes()
                        && lease.generation() == self.fence.character_lease_generation
                })
            && runtime
                .read_actor_position(self.actor)
                .is_ok_and(|at| at == self.at)
    }
}

pub struct GroundUseTurn(pub GroundUseProof, pub SourceActorReservation);

impl GroundUseTurn {
    pub fn release(self, runtime: &mut ChannelRuntimeV1) {
        if runtime
            .release_source_actors_after_observed_outcome(self.1, &self.0)
            .is_err()
        {
            runtime.retire_owner_cycle();
        }
    }
}

pub struct PendingGroundUse {
    pub turn: GroundUseTurn,
    pub retained: bool,
    pub character: crate::domain::CharacterId,
    pub request: QuestTransitionRequest,
    pub receipt: GroundUseReceipt,
}

#[derive(Clone)]
pub enum GroundUseReceipt {
    Tool(Vec<u8>),
    World(Box<QuestWorldToolContext>),
}

pub struct GroundUseGuard<'a, 'r> {
    pub owner:
        &'a super::super::activity_runtime::SharedOwner<'r, tokio::sync::Mutex<ChannelRuntimeV1>>,
    pub cancelled: &'a std::sync::Mutex<Vec<GroundUseTurn>>,
    pub turn: Option<GroundUseTurn>,
}

impl GroundUseGuard<'_, '_> {
    pub fn affected(&self) -> Option<&[ExactActorRef]> {
        Some(&self.turn.as_ref()?.0.affected)
    }
}

#[derive(Clone)]
pub struct PendingGroundActors {
    pub actors: Vec<ExactActorRef>,
    pub turn: std::sync::Arc<std::sync::Mutex<Option<GroundUseTurn>>>,
}

impl PendingGroundActors {
    pub fn new(actors: &[ExactActorRef]) -> Self {
        Self {
            actors: actors.to_vec(),
            turn: Default::default(),
        }
    }

    // Once the write can be sent, the receipt owner retains the installed
    // reservation even if the caller is cancelled or the commit ACK is lost.
    pub fn retain(&self, guard: &mut GroundUseGuard<'_, '_>) -> bool {
        let mut pending = self
            .turn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.is_some() {
            return false;
        }
        *pending = guard.turn.take();
        pending.is_some()
    }

    pub fn release(&self, runtime: &mut ChannelRuntimeV1) {
        let turn = self
            .turn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(turn) = turn {
            turn.release(runtime);
        }
    }
}

impl Drop for GroundUseGuard<'_, '_> {
    fn drop(&mut self) {
        if let Some(turn) = self.turn.take() {
            if let Ok(mut runtime) = self.owner.try_lock() {
                turn.release(&mut runtime);
            } else if let Ok(mut pending) = self.cancelled.lock() {
                pending.push(turn);
            }
        }
    }
}
