use super::super::ComposedFreshAdmission;
use super::runtime::{SoulpitActivityBinding, SoulpitRuntimeError};
use crate::durability::soulpit::{
    SoulpitStepOutcome, SoulpitStepRequest, SoulpitStoredEncounter, SoulpitWriteError,
};
use crate::foundation::GameSessionId;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn commit_soulpit_progress(
        &self,
        species: &str,
        request: SoulpitStepRequest,
    ) -> Result<SoulpitStepOutcome, SoulpitWriteError> {
        self.activities()
            .commit_soulpit_progress(species, request)
            .await
    }

    pub(in crate::gameplay_transport) async fn queue_committed_soulpit_completion(
        &self,
        binding: SoulpitActivityBinding,
    ) -> Result<(), SoulpitRuntimeError> {
        self.activities()
            .queue_committed_soulpit_completion(binding)
            .await
    }

    pub(super) fn queue_soulpit_completion_for(
        &self,
        stored: &SoulpitStoredEncounter,
        recipient: Option<GameSessionId>,
    ) -> Result<(), SoulpitRuntimeError> {
        self.activities()
            .queue_soulpit_completion_for(stored, recipient)
    }
}
