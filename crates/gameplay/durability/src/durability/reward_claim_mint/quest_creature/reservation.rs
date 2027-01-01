//! Reserve the participants observed in one Channel turn until the reward settles.
use super::*;
use oteryn_gameplay_entities::CarrierError;
pub use oteryn_gameplay_entities::carrier::runtime_actor_source_reservation::QuestParticipantReservation;
use sha2::{Digest, Sha256};

pub struct ReservedQuestCreature<'lane> {
    proof: QuestCreatureUseProof<'lane>,
    participants: QuestParticipantReservation,
}
impl<'lane> ReservedQuestCreature<'lane> {
    pub fn acquire(
        runtime: &mut ChannelRuntimeV1,
        request: QuestCreatureRequest<'_>,
        corpse: Option<[u8; 16]>,
        fresh: Option<QuestCorpseOperand>,
        permit: &'lane SpellLanePermit,
    ) -> Option<Self> {
        let QuestCreatureRequest {
            actor,
            fence,
            command,
            callback,
            intent,
        } = request;
        permit.check_scope(fence.runtime_scope).ok()?;
        let proof = if callback.corpse_target.is_some() {
            QuestCreatureUseProof::snapshot_read_current_corpse(runtime, request, corpse?, permit)?
        } else if let Some(operand) = fresh {
            QuestCreatureUseProof::snapshot_read_corpse(runtime, request, operand, permit)?
        } else {
            QuestCreatureUseProof::snapshot_read_current(
                runtime, actor, fence, command, callback, intent,
            )?
        };
        let participants = QuestParticipantReservation::acquire(
            runtime,
            actor,
            command,
            proof.live_target(),
            Sha256::digest(
                oteryn_protocol_oteryn::world_object::encode_item_use_intent(intent).ok()?,
            )
            .into(),
        )
        .ok()?;
        Some(Self {
            proof,
            participants,
        })
    }
    pub fn proof(&self) -> &QuestCreatureUseProof<'_> {
        &self.proof
    }
    pub fn release(self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
        self.participants.release(runtime)
    }
    pub fn into_participants(self) -> QuestParticipantReservation {
        self.participants
    }
}
