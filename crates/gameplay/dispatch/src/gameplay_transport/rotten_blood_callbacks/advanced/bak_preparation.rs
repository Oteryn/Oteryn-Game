//! Retain the actual FIRST think across the existing durable owner boundary.
//! Entry, movement and later think occurrences cannot replace its causal key.
use super::*;
use crate::durability::quest_state::rotten_flame::BakFirstThinkClaim;
use crate::durability::quest_state::rotten_flame::PreparedBakEssences;

impl super::super::super::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn drain_bak_first_think_claims(&self) {
        let Some(native) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        else {
            return;
        };
        let (claim, prefix) = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let prefix = match super::super::source_prefix(
                &runtime,
                &states,
                native,
                DueKind::BakFirstThink,
                self.owner_now().get(),
            ) {
                Ok(prefix) => prefix,
                Err(()) => return,
            };
            let Some(pending) = states
                .rotten_blood_callbacks
                .advanced
                .first_think
                .as_ref()
                .filter(|p| !p.resolved && p.claim.current(&runtime))
            else {
                return;
            };
            (Arc::clone(&pending.claim), prefix)
        };
        let Ok(proof) = self.root.commit_bak_first_think(self.holder, &claim).await else {
            return;
        };
        if !proof.publication_pending() {
            let Some(_permit) = self.optional_spell_lane_permit().await else {
                return;
            };
            self.acknowledge_bak_first_think(&claim, proof, prefix.as_ref())
                .await;
            return;
        }
        let Some(origin) = proof.origin() else {
            return;
        };
        let Some(registered) = self
            .activity_runtimes
            .get(origin.runtime_scope(), origin.generation())
        else {
            return;
        };
        let source = self.runtime_view(&registered);
        // Source Channel tag1 precedes destination Instance tag2, for lanes
        // and physical owners alike. No fabricated source Character authority.
        let Some(_source_permit) = source.optional_spell_lane_permit().await else {
            return;
        };
        let Some(_instance_permit) = self.optional_spell_lane_permit().await else {
            return;
        };
        let publication = {
            let source_runtime = source.runtime.lock().await;
            let runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            if !origin.current(&source_runtime)
                || !claim.current(&runtime)
                || prefix
                    .as_ref()
                    .is_some_and(|prefix| !prefix.current(&runtime, &states))
            {
                return;
            }
            let Some(pending) = states
                .rotten_blood_callbacks
                .advanced
                .first_think
                .as_mut()
                .filter(|pending| !pending.resolved && Arc::ptr_eq(&pending.claim, &claim))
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
        self.acknowledge_bak_first_think(&claim, published, prefix.as_ref())
            .await;
    }
    async fn acknowledge_bak_first_think(
        &self,
        claim: &Arc<BakFirstThinkClaim>,
        proof: PreparedBakEssences,
        prefix: Option<&super::super::SourcePrefix>,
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
