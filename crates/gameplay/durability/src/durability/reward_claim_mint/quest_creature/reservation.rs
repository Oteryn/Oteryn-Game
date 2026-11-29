//! Reserve the participants observed in one Channel turn until the reward settles.
use super::*;
use crate::foundation::GameSessionId;
use oteryn_gameplay_entities::carrier::runtime_actor_source_reservation::{
    SourceActorReservation, SourceActorReservationProof, source_reservation_seal,
};
use oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback;
use sha2::{Digest, Sha256};

struct Participants {
    actor: ExactActorRef,
    command: CommandRef,
    target: Vec<ExactActorRef>,
    binding: [u8; 32],
}
impl source_reservation_seal::Sealed for Participants {}
impl SourceActorReservationProof for Participants {
    fn owner(&self) -> (ExactActorRef, GameSessionId) {
        (self.actor, self.command.game_session_id())
    }
    fn event_identity(&self) -> [u8; 16] {
        u128::from(self.command.command_id().get()).to_be_bytes()
    }
    fn source_binding_digest(&self) -> [u8; 32] {
        self.binding
    }
    fn affected_actors(&self) -> &[ExactActorRef] {
        &self.target
    }
    fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.binding().runtime_scope() == self.actor.runtime_scope()
            && runtime.binding().scope_generation() == self.actor.scope_generation()
            && runtime
                .bound_attacker_lease(self.actor, self.command.game_session_id())
                .is_ok()
    }
}
pub struct ReservedQuestCreature<'lane> {
    proof: QuestCreatureUseProof<'lane>,
    participants: QuestParticipantReservation,
}
/// The exact reserved slots, independent of the lane-borrowing admission proof.
pub struct QuestParticipantReservation {
    participants: Participants,
    reservation: SourceActorReservation,
}
impl<'lane> ReservedQuestCreature<'lane> {
    pub fn acquire(
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterGameplayFence,
        command: CommandRef,
        callback: &RewardCallback,
        intent: &UseIntent,
        corpse: Option<[u8; 16]>,
        fresh: Option<QuestCorpseOperand>,
        permit: &'lane SpellLanePermit,
    ) -> Option<Self> {
        permit.check_scope(fence.runtime_scope).ok()?;
        let proof = if callback.corpse_target.is_some() {
            QuestCreatureUseProof::snapshot_read_current_corpse(
                runtime, actor, fence, command, callback, intent, corpse?, permit,
            )?
        } else if let Some(operand) = fresh {
            QuestCreatureUseProof::snapshot_read_corpse(
                runtime, actor, fence, command, callback, intent, operand, permit,
            )?
        } else {
            QuestCreatureUseProof::snapshot_read_current(
                runtime, actor, fence, command, callback, intent,
            )?
        };
        let participants = Participants {
            actor,
            command,
            target: proof.live_target().into_iter().collect(),
            binding: Sha256::digest(
                oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent).ok()?,
            )
            .into(),
        };
        let mut reservation = runtime
            .prepare_source_actor_reservation(&participants)
            .ok()?;
        runtime
            .reserve_source_actors(&mut reservation, &participants)
            .ok()?;
        Some(Self {
            proof,
            participants: QuestParticipantReservation {
                participants,
                reservation,
            },
        })
    }
    pub fn proof(&self) -> &QuestCreatureUseProof<'_> {
        &self.proof
    }
    pub fn release(self, runtime: &mut ChannelRuntimeV1) -> Result<(), ()> {
        self.participants.release(runtime)
    }
    pub fn into_participants(self) -> QuestParticipantReservation {
        self.participants
    }
}
impl QuestParticipantReservation {
    pub fn release_if_current(self, runtime: &mut ChannelRuntimeV1) {
        let actor = self.participants.actor;
        if runtime.binding().runtime_scope() == actor.runtime_scope()
            && runtime.binding().scope_generation() == actor.scope_generation()
            && self.release(runtime).is_err()
        {
            runtime.retire_owner_cycle();
        }
    }
    fn release(self, runtime: &mut ChannelRuntimeV1) -> Result<(), ()> {
        runtime
            .release_source_actors_after_observed_outcome(self.reservation, &self.participants)
            .map_err(|_| ())
    }
}
