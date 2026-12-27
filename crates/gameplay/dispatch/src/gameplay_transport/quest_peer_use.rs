//! Resolve peer quest predicates from an exact, nearby live player, never client IDs alone.
use super::{ComposedFreshAdmission, connection::UseCommand};
use crate::durability::reward_claim_mint::quest_peer::QuestPeerUseProof;
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::world_object::UseIntent;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn quest_peer_use(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
    ) -> Result<Option<QuestPeerUseProof>, ()> {
        self.quests().quest_peer_use(actor, command, intent).await
    }
}
