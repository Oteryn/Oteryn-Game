//! Retain the actual FIRST think across the existing durable owner boundary.
//! Entry, movement and later think occurrences cannot replace its causal key.

impl super::super::super::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn drain_bak_first_think_claims(&self) {
        let Some((claim, prefix)) = self.quests().next_bak_first_think().await else {
            return;
        };
        let Ok(proof) = self.root.commit_bak_first_think(self.holder, &claim).await else {
            return;
        };
        if !proof.publication_pending() {
            let Some(_permit) = self.optional_spell_lane_permit().await else {
                return;
            };
            self.quests()
                .acknowledge_bak_first_think(&claim, proof, prefix.as_ref())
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
        self.quests()
            .publish_bak_first_think(&source.owners, &claim, proof, prefix.as_ref())
            .await;
    }
}
