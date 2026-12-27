//! Retain the actual FIRST think across the existing durable owner boundary.
//! Entry, movement and later think occurrences cannot replace its causal key.

use crate::durability::quest_state::rotten_flame::{BakFirstThinkClaim, PreparedBakEssences};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::rotten_blood_callbacks::SourcePrefix;
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionOwners;
use oteryn_gameplay_dispatch_core::gameplay_transport::rotten_blood_callbacks::advanced::DueKind;
use std::sync::Arc;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// The retained FIRST think that is next in the source order, with the prefix that bounds it.
    pub async fn next_bak_first_think(
        &self,
    ) -> Option<(Arc<BakFirstThinkClaim>, Option<SourcePrefix>)> {
        let native = self
            .active_generation
            .and_then(|active| active.native_gameplay())?;
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let prefix = match self.host.source_prefix(
            &runtime,
            &states,
            native,
            DueKind::BakFirstThink,
            self.owner_now().get(),
        ) {
            Ok(prefix) => prefix,
            Err(()) => return None,
        };
        let pending = states
            .rotten_blood_callbacks
            .advanced
            .first_think
            .as_ref()
            .filter(|p| !p.resolved && p.claim.current(&runtime))?;
        Some((Arc::clone(&pending.claim), prefix))
    }

    /// Publish the reset of the origin while the caller holds the lanes of both runtimes.
    /// `source` is the admission over the runtime of the origin of `proof`.
    pub async fn publish_bak_first_think(
        &self,
        source: &AdmissionOwners<'_, '_, '_>,
        claim: &Arc<BakFirstThinkClaim>,
        proof: PreparedBakEssences,
        prefix: Option<&SourcePrefix>,
    ) {
        let Some(origin) = proof.origin() else {
            return;
        };
        let publication = {
            let source_runtime = source.runtime.lock().await;
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if !origin.current(&source_runtime)
                || !claim.current(&runtime)
                || prefix.is_some_and(|prefix| !prefix.current(&runtime, &states))
            {
                return;
            }
            let Some(pending) = states
                .rotten_blood_callbacks
                .advanced
                .first_think
                .as_mut()
                .filter(|pending| !pending.resolved && Arc::ptr_eq(&pending.claim, claim))
            else {
                return;
            };
            if let Some(publication) = &pending.publication {
                Arc::clone(publication)
            } else {
                let Some(map) = source.bundle_map() else {
                    return;
                };
                let Some(publication) =
                    crate::gameplay_transport::quest_callbacks::prepare_bak_public_reset(
                        &source_runtime,
                        map,
                        proof,
                    )
                else {
                    return;
                };
                let publication = Arc::new(publication);
                // The exact historical reset result survives Unknown; never
                // resnapshot an already-reset tile as a different nil result.
                pending.publication = Some(Arc::clone(&publication));
                publication
            }
        };
        let Ok(published) = self
            .root
            .commit_bak_phase_publication(self.holder, &publication)
            .await
        else {
            return;
        };
        self.acknowledge_bak_first_think(claim, published, prefix)
            .await;
    }

    pub async fn acknowledge_bak_first_think(
        &self,
        claim: &Arc<BakFirstThinkClaim>,
        proof: PreparedBakEssences,
        prefix: Option<&SourcePrefix>,
    ) {
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if !claim.current(&runtime)
            || proof.current_mask(&runtime).is_none()
            || prefix.is_some_and(|prefix| !prefix.current(&runtime, &states))
        {
            return;
        }
        let Some(pending) = states
            .rotten_blood_callbacks
            .advanced
            .first_think
            .as_mut()
            .filter(|p| Arc::ptr_eq(&p.claim, claim))
        else {
            return;
        };
        pending.resolved = true;
        states.rotten_blood_callbacks.prepared_bak = Some(proof);
        states.owner_wake.notify_one();
    }
}
