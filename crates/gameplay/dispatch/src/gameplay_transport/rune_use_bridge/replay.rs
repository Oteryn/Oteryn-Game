//! Legacy USE replay binding composed with the existing native retained-batch owner.
use super::super::actor_spell::NativeCastDispatch;
use super::ComposedFreshAdmission;
use crate::foundation::ExactActorRef;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn replay_legacy_rune(
        &self,
        actor: ExactActorRef,
        command: super::super::connection::UseCommand,
        original: &oteryn_protocol_oteryn::world_object::UseIntent,
    ) -> NativeCastDispatch {
        self.combat()
            .replay_legacy_rune(actor, command, original)
            .await
    }
}
