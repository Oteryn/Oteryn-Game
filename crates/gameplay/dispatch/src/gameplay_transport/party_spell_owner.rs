//! The source spell party view joins a same-transaction strong World read with current
//! colocated physical actors/player states. It never authorizes membership from Slot cache.
use crate::foundation::{ExactActorRef, GameSessionId};

pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::party_spell_owner::cast_party_world;
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::party_spell_owner::read_source_party_world_in_transaction;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::party_spell_owner::SourcePartyWorld;

impl super::chat_intent::host::ComposedFreshAdmission<'_, '_, '_> {
    pub async fn refresh_source_party_presence(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.combat()
            .refresh_source_party_presence(actor, session)
            .await
    }
    pub async fn drain_source_party_expiry(&self) -> Option<usize> {
        self.combat().drain_source_party_expiry().await
    }

    pub async fn drain_source_party_offline_presence(&self) -> Option<usize> {
        self.combat().drain_source_party_offline_presence().await
    }
    pub async fn refresh_source_party_serene(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u64, oteryn_protocol_oteryn::actor_spell::ActorVitals)> {
        self.combat()
            .refresh_source_party_serene(actor, session)
            .await
    }
}
