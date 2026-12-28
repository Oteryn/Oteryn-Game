//! Retained addEvent work uses the same scoped physical Item owner as Pods.

use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::DueKind;
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::portals::Pending;
use std::sync::Arc;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[cfg(any(test, feature = "test-support"))]
    pub async fn drain_rotten_portal_callbacks(&self) {
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return;
        };
        if let Err(error) = self.resolve_rotten_portal_callbacks(&permit).await {
            error.report();
        }
    }

    /// One scheduled callback, keeping its full read/write unit together.
    pub async fn drain_rotten_portal_callback_unit(&self) {
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return;
        };
        if let Err(error) = self
            .resolve_rotten_portal_callbacks_limited(&permit, 1)
            .await
        {
            error.report();
        }
    }

    pub async fn resolve_rotten_portal_callbacks(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<(), oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError>
    {
        self.resolve_rotten_portal_callbacks_limited(permit, 8)
            .await
    }

    pub async fn resolve_rotten_portal_callbacks_limited(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        limit: usize,
    ) -> Result<(), oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError>
    {
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return Ok(());
        };
        for _ in 0..limit {
            let now = self.owner_now().get();
            let (pending, prefix, binding) = {
                let runtime = self.runtime.lock().await;
                let states = self.states.spell_states.lock().await;
                let prefix = match self.host.source_prefix(
                    &runtime,
                    &states,
                    native,
                    DueKind::PortalItem,
                    now,
                ) {
                    Ok(prefix) => prefix,
                    Err(()) => return Ok(()),
                };
                let advanced = &states.rotten_blood_callbacks.advanced;
                // A synchronous STEP's unknown result precedes later expiry or
                // creation callbacks; they must not consume its current Item.
                let pending = if let Some(prefix) = &prefix {
                    advanced
                        .portals
                        .iter()
                        .filter(|p| p.original_due <= prefix.through && p.callback.due_us() <= now)
                        .min_by_key(|p| p.original_due)
                        .map(|p| Arc::clone(&p.callback))
                } else {
                    crate::gameplay_transport::rotten_blood_callbacks::advanced::step::ready(
                        &advanced.steps,
                        now,
                    )
                    .or_else(|| {
                        if !advanced.steps.is_empty() {
                            return None;
                        }
                        advanced
                            .portals
                            .iter()
                            .find(|p| p.callback.due_us() <= now)
                            .map(|p| Arc::clone(&p.callback))
                    })
                };
                (pending, prefix, oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::context(&runtime))
            };
            let Some(pending) = pending else {
                return Ok(());
            };
            if let Err(error) = self
                .root
                .commit_rotten_portal_callback(permit, self.character, self.holder, &pending, now)
                .await
            {
                #[cfg(any(test, feature = "test-support"))]
                eprintln!(
                    "SRX3_ROTTEN_PORTAL_CALLBACK_REFUSED create={} at={:?} error={error:?}",
                    pending.is_create(),
                    pending.position()
                );
                return Err(error.into());
            }
            self.states.loop_ground.invalidate();
            let expiry = if pending.is_create() {
                match pending.expiry() {
                    Ok(expiry) => Some(Arc::new(expiry)),
                    Err(_) => return Ok(()),
                }
            } else {
                None
            };
            let mut runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if runtime.owner_fence().is_err()
                || binding != oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::context(&runtime)
                || prefix
                    .as_ref()
                    .is_some_and(|prefix| !prefix.current(&runtime, &states))
                || !states
                    .rotten_blood_callbacks
                    .advanced
                    .portals
                    .iter()
                    .any(|p| Arc::ptr_eq(&p.callback, &pending))
            {
                return Ok(());
            }
            if self
                .host
                .committed(&mut runtime, &mut states, &pending)
                .is_err()
            {
                return Ok(());
            }
            let advanced = &mut states.rotten_blood_callbacks.advanced;
            if pending.is_create() {
                advanced
                    .active_portals
                    .retain(|old| old.position() != pending.position());
                advanced.active_portals.push(Arc::clone(&pending));
            } else {
                advanced
                    .active_portals
                    .retain(|old| old.position() != pending.position());
            }
            let queue = &mut states.rotten_blood_callbacks.advanced.portals;
            queue.retain(|p| !Arc::ptr_eq(&p.callback, &pending));
            if let Some(expiry) = expiry {
                queue.push(Pending::from_callback(expiry));
            }
            states.owner_wake.notify_one();
            if prefix.is_some() {
                return Ok(());
            }
        }
        Ok(())
    }
}
