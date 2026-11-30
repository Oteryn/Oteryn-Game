//! The installed physical owner, without copying or exporting its non-clonable fence.
use super::*;

impl ChannelRuntimeV1 {
    /// A session-independent spawn by the current Channel owner using its qualified creature.
    pub fn admit_current_native_world_creature(
        &mut self,
        creature: &str,
        at: MovementLocalPosition,
        map_admits: impl FnOnce(&ChannelRuntimeV1, MovementLocalPosition) -> Option<bool>,
    ) -> Result<ExactActorRef, EncounterSpawnError> {
        self.owner_fence().map_err(EncounterSpawnError::Native)?;
        let policy = self
            .companion_policy(creature)
            .map_err(EncounterSpawnError::Native)?;
        self.admit_native_masterless_at(
            creature,
            &policy.definition_revision,
            self.content_pin().server_artifact_digest(),
            at,
            map_admits,
        )
    }

    pub fn admit_current_native_encounter_masterless(
        &mut self,
        stamp: oteryn_gameplay_foundation::foundation::RuntimeWorkStamp,
        parent: ExactActorRef,
        spec: &NativeEncounterSpawnSpec,
        at: MovementLocalPosition,
        map_admits: impl FnOnce(&ChannelRuntimeV1, MovementLocalPosition) -> Option<bool>,
    ) -> Result<ExactActorRef, EncounterSpawnError> {
        self.admit_native_encounter_masterless_bound(
            None, stamp, parent, spec, at, map_admits, None,
        )
    }

    pub fn remove_current_native_encounter_subject(
        &mut self,
        stamp: oteryn_gameplay_foundation::foundation::RuntimeWorkStamp,
        actor: ExactActorRef,
        expected_key: &str,
        expected_content: [u8; 32],
    ) -> Result<(), CarrierError> {
        if !self.owner_fence()?.accepts_stamp(stamp) {
            return Err(CarrierError::WrongScope);
        }
        self.remove_native_masterless_subject(actor, expected_key, expected_content)
    }
}
