//! Retain the actual FIRST think across the existing durable owner boundary.
//! Entry, movement and later think occurrences cannot replace its causal key.

use crate::durability::quest_state::rotten_flame::{BakFirstThinkClaim, PreparedBakEssences};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use std::sync::Arc;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn acknowledge_bak_first_think(
        &self,
        claim: &Arc<BakFirstThinkClaim>,
        proof: PreparedBakEssences,
        prefix: Option<&crate::gameplay_transport::rotten_blood_callbacks::SourcePrefix>,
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
