//! Core part of `gameplay_transport::atelier`, moved unchanged from `oteryn-gameplay-dispatch`.

#[cfg(any(test, feature = "test-support"))]
pub mod checkout_probe;
pub mod v2;

use oteryn_gameplay_progression::atelier::{
    AtelierAction, AtelierCommit, AtelierRefusal, AtelierState,
};

/// Pure state-transition boundary; the wire path below adds the admitted Character fence,
/// ordinary item/fee custody and immutable durable receipts.
pub fn dispatch_atelier(
    state: &mut AtelierState,
    expected_revision: u64,
    action: AtelierAction,
) -> Result<AtelierCommit, AtelierRefusal> {
    state.commit(expected_revision, action)
}

impl super::AdmissionOwners<'_, '_, '_> {
    pub async fn reload_gem_build_projection(
        &self,
        session: crate::foundation::GameSessionId,
        character: crate::domain::CharacterId,
    ) -> Result<(), crate::durability::character_progression::CharacterProgressionError> {
        use crate::durability::character_progression::CharacterProgressionError as Error;
        // Refresh current committed rows after the caller releases the spell lane.
        // A projection checkout never reissues the mutation or marks it as prewrite.
        let retry = super::AdmissionRetryBudget::for_command(self.root);
        let (allocation, atelier, _slot) = loop {
            let slot = self.revision_sequencer.acquire(character).await;
            #[cfg(any(test, feature = "test-support"))]
            let checkout =
                checkout_probe::hold(self.root, checkout_probe::Read::GemBuildProjection);
            let read = self.root.read_character_gem_build(
                self.character,
                character,
                std::sync::Arc::clone(self.wheel_ruleset.as_ref().ok_or(Error::InvalidInput)?),
            );
            #[cfg(any(test, feature = "test-support"))]
            let read = checkout_probe::beside(checkout, read);
            let result = read.await;
            match result {
                Ok((allocation, atelier)) => break (allocation, atelier, slot),
                Err(Error::Unavailable(error)) if error.is_holder_unavailable() => {
                    drop(slot);
                    if !retry.retries_holder_until_deadline().await {
                        return Err(Error::Unavailable(
                            crate::durability::DurabilityError::Unavailable,
                        ));
                    }
                }
                Err(_) => {
                    return Err(Error::Unavailable(
                        crate::durability::DurabilityError::Unavailable,
                    ));
                }
            }
        };
        self.states
            .atelier_sessions
            .lock()
            .map_err(|_| Error::Unavailable(crate::durability::DurabilityError::Unavailable))?
            .insert(session, atelier);
        self.states
            .wheel_sessions
            .lock()
            .map_err(|_| Error::Unavailable(crate::durability::DurabilityError::Unavailable))?
            .insert(session, Some(allocation));
        Ok(())
    }
}
