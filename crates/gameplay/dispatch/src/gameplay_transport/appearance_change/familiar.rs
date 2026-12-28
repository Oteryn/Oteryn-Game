//! Familiar appearance commands reuse the fenced familiar checkpoint owner.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn familiar_appearance_command(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        kind: u32,
        payload: &[u8],
    ) -> Option<Vec<u8>> {
        self.items()
            .familiar_appearance_command(actor, command, kind, payload)
            .await
    }
}
