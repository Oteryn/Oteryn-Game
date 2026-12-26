//! Resolve each canonical main area's durable selection before the native spawn loop.
use super::*;
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::connection::{AdmissionRefusal, refuse_permanently};

/// Why the durable selection was not applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum RespawnInitRefusal {
    /// The holder, the lane or the runtime can be free on a later attempt.
    Retry,
    /// This node's content does not match the stored World; the token names what differs.
    Permanent(&'static str),
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn initialize_cyclopedia_respawn(
        &self,
    ) -> Result<(), RespawnInitRefusal> {
        use RespawnInitRefusal::{Permanent, Retry};
        // Other admitted map features do not imply qualified W12 content.
        if self.cyclopedia_content().is_none() {
            return Ok(());
        }
        let Some(map) = self.bundle_map() else {
            return Ok(());
        };
        let table = &map.overlay.base().subareas;
        if table.masks.is_empty() {
            return Ok(());
        }
        let Some(native) = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
        else {
            return Err(Permanent("native_content_missing"));
        };
        let permit = self.optional_spell_lane_permit().await.ok_or(Retry)?;
        let binding = {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().map_err(|_| Retry)?;
            runtime.binding()
        };
        let legacy_area = content::legacy_area(table, map.entry_start)
            .ok_or(Permanent("cyclopedia_legacy_area_missing"))?;
        let improved = self
            .root
            .prepare_cyclopedia_epoch(
                self.character,
                self.holder,
                &permit,
                crate::durability::character_cyclopedia::CyclopediaWorldBinding {
                    scope: binding.runtime_scope(),
                    generation: binding.scope_generation().get(),
                    bundle: map.overlay.base().digest(),
                    epoch: self.reset_epoch,
                    main_areas: content::main_areas(table),
                    legacy_area,
                },
            )
            .await
            .map_err(|error| error.permanent_reason().map_or(Retry, Permanent))?;
        let mut runtime = self.runtime.lock().await;
        runtime.owner_fence().map_err(|_| Retry)?;
        let current = runtime.binding();
        if current.runtime_scope() != binding.runtime_scope()
            || current.scope_generation() != binding.scope_generation()
        {
            return Err(Retry);
        }
        runtime
            .apply_cyclopedia_respawn(
                |cell| {
                    u16::try_from(cell.x)
                        .ok()
                        .zip(u16::try_from(cell.y).ok())
                        .zip(i8::try_from(-cell.floor).ok())
                        .and_then(|((x, y), floor)| table.resolve(x, y, floor))
                        .is_some_and(|(area, _)| improved.contains(&area))
                },
                |key| native.policies().cyclopedia_respawn_eligible(key),
            )
            .map_err(|_| Retry)?;
        Ok(())
    }

    /// The same step for one login: a passing failure is retried within `budget`, a permanent
    /// one is named to the operator and refused at once, with the client's usual silent refusal.
    pub(in crate::gameplay_transport) async fn admit_cyclopedia_respawn(
        &self,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<(), AdmissionRefusal> {
        budget
            .retry_unavailable(async || match self.initialize_cyclopedia_respawn().await {
                Ok(()) => Ok(Ok(())),
                Err(RespawnInitRefusal::Retry) => Err(AdmissionRefusal::Unavailable),
                Err(RespawnInitRefusal::Permanent(reason)) => Ok(Err(reason)),
            })
            .await?
            .map_err(|reason| refuse_permanently("cyclopedia_respawn", reason))
    }
}
