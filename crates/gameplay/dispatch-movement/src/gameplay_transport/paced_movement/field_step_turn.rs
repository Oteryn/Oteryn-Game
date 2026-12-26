//! The Channel guards of one step around its detached field read.
use crate::durability::spell_owner_commit::{SpellLanePermit, SpellLaneReadFence};
use crate::durability::{CheckoutResult, IssuedSemanticPass};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::host::{
    AdmissionOwners, AdmissionRefusal, ChannelSpellStates, MovementHost, MovementOwner,
};
use crate::movement::MovementError;
use oteryn_gameplay_world::world_runtime::LocalObjectRuntime;
use tokio::sync::MutexGuard;

pub struct FieldStepTurn<'owner> {
    pub permit: SpellLanePermit,
    pub runtime: MutexGuard<'owner, ChannelRuntimeV1>,
    pub states: MutexGuard<'owner, ChannelSpellStates>,
    pub objects: Option<MutexGuard<'owner, LocalObjectRuntime>>,
}

impl FieldStepTurn<'_> {
    pub fn try_resume<'owner>(
        owner: &'owner AdmissionOwners<'_, '_, '_>,
        lane: &SpellLaneReadFence,
        object_revision: Option<u64>,
    ) -> Result<FieldStepTurn<'owner>, crate::durability::DurabilityError> {
        use crate::durability::DurabilityError::Unavailable;
        let permit = owner.spell_lane.try_resume_read(lane).ok_or(Unavailable)?;
        Self::bind(owner, permit, object_revision)
    }

    pub fn bind<'owner>(
        owner: &'owner AdmissionOwners<'_, '_, '_>,
        permit: SpellLanePermit,
        object_revision: Option<u64>,
    ) -> Result<FieldStepTurn<'owner>, crate::durability::DurabilityError> {
        use crate::durability::DurabilityError::Unavailable;
        let runtime = owner.runtime.try_lock().map_err(|_| Unavailable)?;
        let states = owner
            .states
            .spell_states
            .try_lock()
            .map_err(|_| Unavailable)?;
        let objects = if let Some(revision) = object_revision {
            let objects = owner.door.try_lock().map_err(|_| Unavailable)?;
            if objects.revision() != revision {
                return Err(Unavailable);
            }
            Some(objects)
        } else {
            None
        };
        Ok(FieldStepTurn {
            permit,
            runtime,
            states,
            objects,
        })
    }
}

/// A bypassed field read still returns its checked-out holder observably
/// before a subsequent movement callback acquires current authority.
pub async fn return_unused_field_step_pass(
    pass: Result<IssuedSemanticPass, AdmissionRefusal>,
) -> Result<(), MovementError> {
    if let Ok(pass) = pass {
        pass.run(|_, _| Box::pin(async { Ok(()) }))
            .await
            .map_err(|_| MovementError::NotQualified)?;
    }
    Ok(())
}

impl<H: MovementHost> MovementOwner<'_, '_, '_, '_, H> {
    /// Acquire before taking either Channel guard; only checkout is retryable.
    pub fn checkout_field_step_pass(&self) -> CheckoutResult<IssuedSemanticPass> {
        self.root.checkout_semantic_pass()
    }
}
